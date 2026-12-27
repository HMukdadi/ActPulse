use actions_monitor_lib::domain::accounts::{Account, Source};
use actions_monitor_lib::domain::model::{Conclusion, Job, RunStatus};
use actions_monitor_lib::github::client::GitHubClient;
use actions_monitor_lib::domain::costs::{JobTime, System};
use actions_monitor_lib::domain::merge::{Target, Way};
use actions_monitor_lib::domain::pulls::{PullState, Standing, Verdict};
use actions_monitor_lib::ports::{AccountApi, ApiError, Merger, PullSource, HistorySource, JobTimes, RunnerSource, UsageSource, RunControl, RunSource, TokenStore, WorkflowStarter};
use serde_json::json;
use std::sync::Arc;
use wiremock::matchers::{body_json, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

struct Token;
impl TokenStore for Token {
    fn token(&self) -> Option<String> { Some("secret".into()) }
    fn save(&self, _: &str) -> anyhow::Result<()> { Ok(()) }
    fn clear(&self) -> anyhow::Result<()> { Ok(()) }
}

fn client(server: &MockServer) -> GitHubClient {
    GitHubClient::new(server.uri(), Arc::new(Token))
}

fn run_json() -> serde_json::Value {
    json!({ "workflow_runs": [{
        "id": 7, "run_attempt": 2, "name": "CI", "workflow_id": 3, "head_branch": "main",
        "status": "completed", "conclusion": "failure",
        "head_commit": { "message": "fix login\n\nlong body" }, "actor": { "login": "me" },
        "html_url": "https://github.com/me/app/actions/runs/7",
        "created_at": "2026-12-22T10:00:00Z", "updated_at": "2026-12-22T10:05:00Z"
    }]})
}

#[tokio::test]
async fn lists_runs_and_maps_fields() {
    let server = MockServer::start().await;
    Mock::given(method("GET")).and(path("/repos/me/app/actions/runs")).and(query_param("per_page", "50"))
        .and(header("authorization", "Bearer secret"))
        .respond_with(ResponseTemplate::new(200).set_body_json(run_json())
            .insert_header("x-ratelimit-remaining", "4999").insert_header("x-ratelimit-reset", "1800000000"))
        .mount(&server).await;
    let got = client(&server).runs("me/app").await.unwrap();
    let run = &got.data[0];
    assert_eq!((run.id, run.attempt, run.workflow_id), (7, 2, 3));
    assert_eq!((run.repo.as_str(), run.workflow.as_str(), run.branch.as_str()), ("me/app", "CI", "main"));
    assert_eq!((run.status, run.conclusion), (RunStatus::Completed, Some(Conclusion::Failure)));
    assert_eq!((run.commit_message.as_str(), run.actor.as_str()), ("fix login", "me"));
    assert_eq!((got.remaining, got.reset.timestamp()), (4999, 1800000000));
}

#[tokio::test]
async fn reads_one_run() {
    let server = MockServer::start().await;
    Mock::given(method("GET")).and(path("/repos/me/app/actions/runs/7"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&run_json()["workflow_runs"][0]))
        .mount(&server).await;
    let run = client(&server).run("me/app", 7).await.unwrap();
    assert_eq!((run.id, run.attempt, run.repo.as_str()), (7, 2, "me/app"));
    assert_eq!(client(&server).run("me/app", 8).await, Err(ApiError::NotFound));
}

#[tokio::test]
async fn sends_if_none_match_and_reuses_data_on_304() {
    let server = MockServer::start().await;
    Mock::given(method("GET")).and(header("if-none-match", "\"v1\""))
        .respond_with(ResponseTemplate::new(304)).with_priority(1).expect(1).mount(&server).await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(run_json()).insert_header("etag", "\"v1\""))
        .mount(&server).await;
    let c = client(&server);
    assert_eq!(c.runs("me/app").await.unwrap().data.len(), 1);
    assert_eq!(c.runs("me/app").await.unwrap().data[0].id, 7);
}

async fn error_for(template: ResponseTemplate) -> ApiError {
    let server = MockServer::start().await;
    Mock::given(method("GET")).respond_with(template).mount(&server).await;
    client(&server).runs("me/app").await.unwrap_err()
}

#[tokio::test]
async fn maps_401_403_429_404() {
    assert_eq!(error_for(ResponseTemplate::new(401)).await, ApiError::Unauthorized);
    assert_eq!(error_for(ResponseTemplate::new(403)).await, ApiError::Forbidden);
    assert_eq!(error_for(ResponseTemplate::new(404)).await, ApiError::NotFound);
    assert!(matches!(error_for(ResponseTemplate::new(429)).await, ApiError::RateLimited { .. }));
}

#[tokio::test]
async fn a_403_with_nothing_remaining_is_rate_limited() {
    let limited = ResponseTemplate::new(403)
        .insert_header("x-ratelimit-remaining", "0").insert_header("x-ratelimit-reset", "1800000000");
    match error_for(limited).await {
        ApiError::RateLimited { reset } => assert_eq!(reset.timestamp(), 1800000000),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn unreachable_server_is_offline() {
    let c = GitHubClient::new("http://127.0.0.1:1".into(), Arc::new(Token));
    assert_eq!(c.runs("me/app").await.unwrap_err(), ApiError::Offline);
}

#[tokio::test]
async fn jobs_report_the_failed_step() {
    let server = MockServer::start().await;
    Mock::given(path("/repos/me/app/actions/runs/7/jobs")).respond_with(ResponseTemplate::new(200).set_body_json(json!({ "jobs": [
        { "id": 1, "name": "test", "conclusion": "failure", "steps": [
            { "name": "Set up", "conclusion": "success" }, { "name": "Run tests", "conclusion": "failure" }] },
        { "id": 2, "name": "lint", "conclusion": "success", "steps": [] },
        { "id": 3, "name": "refused", "conclusion": "failure", "runner_id": 0, "steps": [] },
        { "id": 4, "name": "lost", "conclusion": "failure", "runner_id": 21, "steps": [] }
    ]}))).mount(&server).await;
    assert_eq!(client(&server).jobs("me/app", 7).await.unwrap(), vec![
        Job { id: 1, name: "test".into(), failed: true, failed_step: Some("Run tests".into()), ran: true },
        Job { id: 2, name: "lint".into(), failed: false, failed_step: None, ran: false },
        Job { id: 3, name: "refused".into(), failed: true, failed_step: None, ran: false },
        Job { id: 4, name: "lost".into(), failed: true, failed_step: None, ran: true },
    ]);
}

#[tokio::test]
async fn reads_why_a_job_was_refused() {
    let server = MockServer::start().await;
    let answer = |id: u64, body| Mock::given(path(format!("/repos/me/app/check-runs/{id}/annotations"))).respond_with(ResponseTemplate::new(200).set_body_json(body));
    answer(1, json!([
        { "annotation_level": "warning", "message": "Node 16 is old" },
        { "annotation_level": "failure", "message": "The job was not started" }
    ])).mount(&server).await;
    answer(2, json!([])).mount(&server).await;
    let c = client(&server);
    assert_eq!(c.refusal("me/app", 1).await.unwrap().as_deref(), Some("The job was not started"));
    assert_eq!(c.refusal("me/app", 2).await.unwrap(), None);
}

#[tokio::test]
async fn rerun_and_cancel_post_the_right_paths() {
    let server = MockServer::start().await;
    for action in ["rerun-failed-jobs", "rerun", "cancel"] {
        Mock::given(method("POST")).and(path(format!("/repos/me/app/actions/runs/7/{action}")))
            .respond_with(ResponseTemplate::new(201)).expect(1).mount(&server).await;
    }
    let c = client(&server);
    c.rerun_failed("me/app", 7).await.unwrap();
    c.rerun_all("me/app", 7).await.unwrap();
    c.cancel("me/app", 7).await.unwrap();
}

#[tokio::test]
async fn job_log_follows_redirect_without_sending_the_token_to_the_other_host() {
    let storage = MockServer::start().await;
    Mock::given(path("/blob")).respond_with(ResponseTemplate::new(200).set_body_string("line one")).mount(&storage).await;
    let server = MockServer::start().await;
    Mock::given(path("/repos/me/app/actions/jobs/1/logs"))
        .respond_with(ResponseTemplate::new(302).insert_header("location", format!("{}/blob", storage.uri()).as_str()))
        .mount(&server).await;
    assert_eq!(client(&server).job_log("me/app", 1).await.unwrap(), "line one");
    let seen = storage.received_requests().await.unwrap();
    assert!(!seen[0].headers.contains_key("authorization"));
}

#[tokio::test]
async fn a_refused_rerun_says_why() {
    let server = MockServer::start().await;
    Mock::given(path("/repos/me/app/actions/runs/7/rerun"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({ "message": "This workflow is already running" })))
        .mount(&server).await;
    Mock::given(path("/repos/me/app/actions/runs/7/cancel"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({ "message": "Resource not accessible by personal access token" })))
        .mount(&server).await;
    let c = client(&server);
    assert_eq!(c.rerun_all("me/app", 7).await, Err(ApiError::Other("GitHub refused: This workflow is already running".into())));
    assert_eq!(c.cancel("me/app", 7).await, Err(ApiError::Forbidden));
}

#[tokio::test]
async fn lists_only_active_workflow_files() {
    let server = MockServer::start().await;
    Mock::given(method("GET")).and(path("/repos/me/app/actions/workflows")).and(query_param("per_page", "100"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "workflows": [
            { "id": 1, "name": "Deploy", "path": ".github/workflows/deploy.yml", "state": "active", "html_url": "u1" },
            { "id": 2, "name": "Old", "path": ".github/workflows/old.yml", "state": "disabled_manually", "html_url": "u2" },
            { "id": 3, "name": "Pages", "path": "dynamic/pages/build", "state": "active", "html_url": "u3" }
        ]})))
        .mount(&server).await;
    let got = client(&server).workflows("me/app").await.unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!((got[0].id, got[0].name.as_str(), got[0].url.as_str()), (1, "Deploy", "u1"));
}

#[tokio::test]
async fn reads_a_file_from_the_chosen_branch_raw() {
    let server = MockServer::start().await;
    Mock::given(method("GET")).and(path("/repos/me/app/contents/.github/workflows/deploy.yml"))
        .and(query_param("ref", "feat/a b&c")).and(header("accept", "application/vnd.github.raw+json"))
        .respond_with(ResponseTemplate::new(200).set_body_string("on: push"))
        .mount(&server).await;
    let got = client(&server).workflow_file("me/app", ".github/workflows/deploy.yml", "feat/a b&c").await.unwrap();
    assert_eq!(got, "on: push");
}

#[tokio::test]
async fn default_branch_and_all_branch_pages() {
    let server = MockServer::start().await;
    Mock::given(method("GET")).and(path("/repos/me/app"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "default_branch": "trunk" })))
        .mount(&server).await;
    let next = format!("<{}/repos/me/app/branches?per_page=100&page=2>; rel=\"next\"", server.uri());
    Mock::given(method("GET")).and(path("/repos/me/app/branches")).and(query_param("page", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([{ "name": "trunk" }])))
        .with_priority(1).mount(&server).await;
    Mock::given(method("GET")).and(path("/repos/me/app/branches"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([{ "name": "dev" }])).insert_header("link", next.as_str()))
        .mount(&server).await;
    let got = client(&server).branches("me/app").await.unwrap();
    assert_eq!(got.default, "trunk");
    assert_eq!(got.names, ["dev", "trunk"]);
}

#[tokio::test]
async fn dispatch_sends_ref_and_inputs() {
    for status in [200, 204] {
        let server = MockServer::start().await;
        Mock::given(method("POST")).and(path("/repos/me/app/actions/workflows/5/dispatches"))
            .and(wiremock::matchers::body_json(json!({ "ref": "main", "inputs": { "env": "staging" } })))
            .respond_with(ResponseTemplate::new(status)).expect(1).mount(&server).await;
        client(&server).dispatch("me/app", 5, "main", &[("env".into(), "staging".into())]).await.unwrap();
    }
}

#[tokio::test]
async fn a_refused_dispatch_shows_githubs_reason() {
    let server = MockServer::start().await;
    Mock::given(method("POST")).and(path("/repos/me/app/actions/workflows/5/dispatches"))
        .respond_with(ResponseTemplate::new(422).set_body_json(json!({ "message": "Required input 'env' not provided" })))
        .mount(&server).await;
    let error = client(&server).dispatch("me/app", 5, "main", &[]).await.unwrap_err();
    assert_eq!(error, ApiError::Other("GitHub refused: Required input 'env' not provided".into()));
}

#[tokio::test]
async fn lists_environment_names() {
    let server = MockServer::start().await;
    Mock::given(method("GET")).and(path("/repos/me/app/environments"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "environments": [{ "name": "prod" }] })))
        .mount(&server).await;
    assert_eq!(client(&server).environments("me/app").await.unwrap(), ["prod"]);
}

#[tokio::test]
async fn reads_every_page_of_jobs() {
    let server = MockServer::start().await;
    let job = |id: u64| json!({ "jobs": [{ "id": id, "name": "j", "conclusion": "success" }] });
    let next = format!("<{}/repos/me/app/actions/runs/1/jobs?page=2>; rel=\"next\"", server.uri());
    Mock::given(method("GET")).and(path("/repos/me/app/actions/runs/1/jobs")).and(query_param("page", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(job(2)))
        .with_priority(1).mount(&server).await;
    Mock::given(method("GET")).and(path("/repos/me/app/actions/runs/1/jobs"))
        .respond_with(ResponseTemplate::new(200).set_body_json(job(1)).insert_header("link", next.as_str()))
        .mount(&server).await;
    let got = client(&server).jobs("me/app", 1).await.unwrap();
    assert_eq!(got.iter().map(|j| j.id).collect::<Vec<_>>(), [1, 2]);
}

#[tokio::test]
async fn whoami_returns_the_login() {
    let server = MockServer::start().await;
    Mock::given(path("/user")).respond_with(ResponseTemplate::new(200).set_body_json(json!({ "login": "me", "id": 1 })))
        .mount(&server).await;
    assert_eq!(client(&server).whoami().await.unwrap(), "me");
}

#[tokio::test]
async fn repo_access_reads_write_permission_across_pages() {
    let server = MockServer::start().await;
    let next = format!("<{}/user/repos?per_page=100&sort=pushed&page=2>; rel=\"next\"", server.uri());
    Mock::given(path("/user/repos")).and(query_param("page", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([{ "full_name": "org/b" }])))
        .with_priority(1).mount(&server).await;
    Mock::given(path("/user/repos"))
        .respond_with(ResponseTemplate::new(200)
            .set_body_json(json!([{ "full_name": "me/a", "permissions": { "push": true } }]))
            .insert_header("link", next.as_str()))
        .mount(&server).await;
    let got = client(&server).repo_access().await.unwrap();
    let seen: Vec<_> = got.iter().map(|r| (r.repo.as_str(), r.can_write)).collect();
    assert_eq!(seen, [("me/a", true), ("org/b", false)]);
}

#[tokio::test]
async fn an_expired_log_is_its_own_error() {
    let server = MockServer::start().await;
    Mock::given(method("GET")).respond_with(ResponseTemplate::new(410)).mount(&server).await;
    assert_eq!(client(&server).job_log("me/app", 1).await.unwrap_err(), ApiError::Gone);
}

#[tokio::test]
async fn a_cancel_that_comes_too_late_says_why() {
    let server = MockServer::start().await;
    let body = json!({ "message": "Cannot cancel a workflow run that is completed." });
    Mock::given(method("POST")).respond_with(ResponseTemplate::new(409).set_body_json(body)).mount(&server).await;
    let error = client(&server).cancel("me/app", 1).await.unwrap_err();
    assert_eq!(error, ApiError::Other("GitHub refused: Cannot cancel a workflow run that is completed.".into()));
}

#[tokio::test]
async fn reads_every_page_of_workflows_and_environments() {
    let server = MockServer::start().await;
    let workflow = |id: u64| json!({ "id": id, "name": "n", "path": ".github/workflows/a.yml", "state": "active", "html_url": "u" });
    for (route, one, two) in [
        ("/repos/me/app/actions/workflows", json!({ "workflows": [workflow(1)] }), json!({ "workflows": [workflow(2)] })),
        ("/repos/me/app/environments", json!({ "environments": [{ "name": "a" }] }), json!({ "environments": [{ "name": "b" }] })),
    ] {
        let next = format!("<{}{route}?page=2>; rel=\"next\"", server.uri());
        Mock::given(path(route)).and(query_param("page", "2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(two)).with_priority(1).mount(&server).await;
        Mock::given(path(route))
            .respond_with(ResponseTemplate::new(200).set_body_json(one).insert_header("link", next.as_str())).mount(&server).await;
    }
    assert_eq!(client(&server).workflows("me/app").await.unwrap().len(), 2);
    assert_eq!(client(&server).environments("me/app").await.unwrap(), ["a", "b"]);
}

#[tokio::test]
async fn a_hash_in_a_file_name_stays_part_of_the_name() {
    let server = MockServer::start().await;
    Mock::given(path("/repos/me/app/contents/.github/workflows/build%20%231.yml"))
        .respond_with(ResponseTemplate::new(200).set_body_string("on: push")).mount(&server).await;
    let file = client(&server).workflow_file("me/app", ".github/workflows/build #1.yml", "main").await;
    assert_eq!(file.unwrap(), "on: push");
}

struct NotAnswering;
impl TokenStore for NotAnswering {
    fn token(&self) -> Option<String> { None }
    fn why_none(&self) -> ApiError { ApiError::Other("not answering".into()) }
    fn save(&self, _: &str) -> anyhow::Result<()> { Ok(()) }
    fn clear(&self) -> anyhow::Result<()> { Ok(()) }
}

#[tokio::test]
async fn a_missing_token_is_reported_with_the_reason_its_store_gives() {
    let client = GitHubClient::new("http://127.0.0.1:9".into(), Arc::new(NotAnswering));
    let error = client.runs("me/app").await.err();
    assert_eq!(error, Some(ApiError::Other("not answering".into())));
}

fn pull_json() -> serde_json::Value {
    json!([{
        "number": 12, "title": "Add login", "draft": true, "user": { "login": "sam" },
        "head": { "sha": "abc123" }, "base": { "ref": "main" }, "html_url": "https://github.com/me/app/pull/12",
        "updated_at": "2026-12-22T10:05:00Z"
    }])
}

#[tokio::test]
async fn open_pulls_are_read() {
    let server = MockServer::start().await;
    Mock::given(method("GET")).and(path("/repos/me/app/pulls")).and(query_param("state", "open"))
        .and(query_param("sort", "updated")).and(query_param("direction", "desc")).and(query_param("per_page", "50"))
        .respond_with(ResponseTemplate::new(200).set_body_json(pull_json()))
        .mount(&server).await;
    let pulls = client(&server).open_pulls("me/app").await.unwrap();
    let p = &pulls[0];
    assert_eq!((p.repo.as_str(), p.number, p.title.as_str()), ("me/app", 12, "Add login"));
    assert_eq!((p.author.as_str(), p.draft, p.head_sha.as_str()), ("sam", true, "abc123"));
    assert_eq!(p.base, "main");
    assert_eq!(p.url, "https://github.com/me/app/pull/12");
}

#[tokio::test]
async fn reviews_are_read_in_order() {
    let server = MockServer::start().await;
    Mock::given(method("GET")).and(path("/repos/me/app/pulls/12/reviews"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            { "state": "APPROVED", "user": { "login": "a" } },
            { "state": "CHANGES_REQUESTED", "user": { "login": "b" } },
            { "state": "DISMISSED", "user": { "login": "c" } },
            { "state": "COMMENTED", "user": null }
        ])))
        .mount(&server).await;
    let got = client(&server).reviews("me/app", 12).await.unwrap();
    let seen: Vec<_> = got.iter().map(|r| (r.reviewer.as_str(), r.verdict)).collect();
    assert_eq!(seen, [("a", Verdict::Approved), ("b", Verdict::ChangesRequested), ("c", Verdict::Dismissed), ("", Verdict::Comment)]);
}

#[tokio::test]
async fn runs_carry_their_commit() {
    let server = MockServer::start().await;
    let mut body = run_json();
    body["workflow_runs"][0]["head_sha"] = json!("abc123");
    body["workflow_runs"][0]["event"] = json!("pull_request");
    Mock::given(method("GET")).respond_with(ResponseTemplate::new(200).set_body_json(body)).mount(&server).await;
    let run = &client(&server).runs("me/app").await.unwrap().data[0];
    assert_eq!((run.head_sha.as_str(), run.event.as_str()), ("abc123", "pull_request"));
}

#[tokio::test]
async fn reads_this_months_usage() {
    let server = MockServer::start().await;
    Mock::given(method("GET")).and(path("/users/me/settings/billing/usage"))
        .and(query_param("year", "2026")).and(query_param("month", "12"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "usageItems": [{
            "date": "2026-12-01", "product": "actions", "sku": "Actions Linux", "unitType": "Minutes",
            "quantity": 12, "grossAmount": 0.75, "netAmount": 0.5, "repositoryName": "app"
        }]})))
        .mount(&server).await;
    let account = Account { id: "a1".into(), login: "me".into(), source: Source::Token };
    let got = client(&server).usage(&account, 2026, 12).await.unwrap();
    assert_eq!((got[0].quantity, got[0].gross_amount, got[0].net_amount, got[0].unit.as_str()), (12.0, 0.75, 0.5, "Minutes"));
    assert_eq!((got[0].repo.as_deref(), got[0].day), (Some("app"), chrono::NaiveDate::from_ymd_opt(2026, 12, 1)));
}

#[tokio::test]
async fn lists_self_hosted_runners() {
    let server = MockServer::start().await;
    Mock::given(method("GET")).and(path("/repos/me/app/actions/runners")).and(query_param("per_page", "100"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "total_count": 2, "runners": [
            { "id": 1, "name": "box", "os": "Linux", "status": "online", "busy": true },
            { "id": 2, "name": "old", "os": "Windows", "status": "offline", "busy": false }
        ]})))
        .mount(&server).await;
    let got = client(&server).runners("me/app").await.unwrap();
    assert_eq!((got[0].name.as_str(), got[0].online, got[0].busy), ("box", true, true));
    assert!(!got[1].online);
}

#[tokio::test]
async fn history_reads_pages_since_a_date_up_to_a_limit() {
    let server = MockServer::start().await;
    // Every page points to another one.
    let next = format!("<{}/repos/me/app/actions/runs?created=%3E%3D2026-11-23&per_page=100&page=2>; rel=\"next\"", server.uri());
    Mock::given(method("GET")).and(path("/repos/me/app/actions/runs"))
        .and(query_param("created", ">=2026-11-23")).and(query_param("per_page", "100"))
        .respond_with(ResponseTemplate::new(200).set_body_json(run_json()).insert_header("link", next.as_str()))
        .expect(10)
        .mount(&server).await;
    let since = chrono::NaiveDate::from_ymd_opt(2026, 11, 23).unwrap();
    let got = client(&server).history("me/app", since).await.unwrap();
    assert_eq!((got.runs.len(), got.capped), (10, true));
}

#[tokio::test]
async fn reads_the_state_of_a_pull() {
    let states = [
        (Some("clean"), Standing::Clean), (Some("dirty"), Standing::Conflict), (Some("unknown"), Standing::Checking), (None, Standing::Checking),
        (Some("blocked"), Standing::Blocked), (Some("behind"), Standing::Blocked), (Some("unstable"), Standing::Blocked),
    ];
    for (state, standing) in states {
        let server = MockServer::start().await;
        let body = json!({ "number": 12, "state": "open", "mergeable": null, "mergeable_state": state, "head": { "sha": "abc" }, "base": { "ref": "main" } });
        Mock::given(path("/repos/me/app/pulls/12")).respond_with(ResponseTemplate::new(200).set_body_json(body)).mount(&server).await;
        let expected = PullState { open: true, standing, head_sha: "abc".into(), base: "main".into() };
        assert_eq!(client(&server).state("me/app", 12).await, Ok(expected), "{state:?}");
    }
}

#[tokio::test]
async fn a_closed_pull_is_not_open() {
    let server = MockServer::start().await;
    let body = json!({ "number": 12, "state": "closed", "mergeable_state": "unknown", "head": { "sha": "abc" }, "base": { "ref": "main" } });
    Mock::given(path("/repos/me/app/pulls/12")).respond_with(ResponseTemplate::new(200).set_body_json(body)).mount(&server).await;
    assert!(!client(&server).state("me/app", 12).await.unwrap().open);
}

fn target() -> Target {
    Target { repo: "me/app".into(), number: 12, sha: "abc".into(), base: "main".into() }
}

/// What a merge gives when GitHub answers this. It is sent exactly once.
async fn merged(answer: ResponseTemplate) -> Result<Option<String>, ApiError> {
    let server = MockServer::start().await;
    Mock::given(method("PUT")).and(path("/repos/me/app/pulls/12/merge"))
        .and(body_json(json!({ "sha": "abc", "merge_method": "squash" })))
        .respond_with(answer).expect(1).mount(&server).await;
    client(&server).merge(&target(), Way::Squash).await
}

#[tokio::test]
async fn merges_with_the_commit_and_the_way() {
    assert_eq!(merged(ResponseTemplate::new(200).set_body_json(json!({ "merged": true, "sha": "made" }))).await, Ok(Some("made".into())));
    // It was merged, even if GitHub does not say how.
    assert_eq!(merged(ResponseTemplate::new(200).set_body_json(json!({ "merged": true }))).await, Ok(None));
    assert_eq!(merged(ResponseTemplate::new(200).set_body_string("?")).await, Ok(None));
}

#[tokio::test]
async fn a_refused_merge_gives_githubs_words() {
    for (status, words) in [(405, "Pull Request is not mergeable"), (409, "Head branch was modified. Review and try the merge again.")] {
        let got = merged(ResponseTemplate::new(status).set_body_json(json!({ "message": words }))).await;
        assert_eq!(got, Err(ApiError::Other(format!("GitHub refused: {words}"))));
    }
}

#[tokio::test]
async fn a_token_that_may_not_merge_is_refused() {
    let body = json!({ "message": "Resource not accessible by personal access token" });
    assert_eq!(merged(ResponseTemplate::new(403).set_body_json(body)).await, Err(ApiError::Forbidden));
}

#[tokio::test]
async fn a_merge_without_a_clear_answer_may_have_happened() {
    for status in [500, 502, 504] {
        assert_eq!(merged(ResponseTemplate::new(status)).await, Err(ApiError::Unclear), "{status}");
    }
}

#[tokio::test]
async fn a_merge_whose_connection_drops_may_have_happened() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    // Takes the request and hangs up.
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        tokio::io::AsyncReadExt::read(&mut socket, &mut [0; 1024]).await.unwrap();
    });
    let got = GitHubClient::new(address.clone(), Arc::new(Token)).merge(&target(), Way::Squash).await;
    assert_eq!(got, Err(ApiError::Unclear));
    server.await.unwrap();
    // Nobody is there: then nothing was sent.
    assert_eq!(GitHubClient::new(address, Arc::new(Token)).merge(&target(), Way::Squash).await, Err(ApiError::Offline));
}

#[tokio::test]
async fn reads_the_way_a_repository_merges() {
    let server = MockServer::start().await;
    let body = json!({ "default_branch": "main", "allow_squash_merge": false, "allow_merge_commit": true, "allow_rebase_merge": true });
    Mock::given(path("/repos/me/app")).respond_with(ResponseTemplate::new(200).set_body_json(body)).mount(&server).await;
    assert_eq!(client(&server).way("me/app").await, Ok(Way::Merge));
}

#[tokio::test]
async fn reads_the_runs_of_a_commit() {
    let server = MockServer::start().await;
    Mock::given(path("/repos/me/app/actions/runs")).and(query_param("head_sha", "abc123")).and(query_param("per_page", "100"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "workflow_runs": [{
            "id": 7, "workflow_id": 1, "html_url": "u", "status": "completed", "conclusion": "success",
            "created_at": "2026-12-22T10:00:00Z", "updated_at": "2026-12-22T10:05:00Z"
        }]})))
        .mount(&server).await;
    let got = client(&server).runs_of("me/app", "abc123").await.unwrap();
    assert_eq!((got.len(), got[0].id, got[0].failed()), (1, 7, Some(false)));
}

#[tokio::test]
async fn reads_the_tree_of_a_run() {
    let server = MockServer::start().await;
    let mut body = run_json();
    body["workflow_runs"][0]["head_commit"]["tree_id"] = json!("t1");
    Mock::given(path("/repos/me/app/actions/runs")).respond_with(ResponseTemplate::new(200).set_body_json(body)).mount(&server).await;
    assert_eq!(client(&server).runs("me/app").await.unwrap().data[0].tree, "t1");
}

#[tokio::test]
async fn reads_every_attempts_job_times() {
    let server = MockServer::start().await;
    let job = |runner: u64, labels: &[&str], group: &str, start: &str, end: &str| json!({
        "id": runner, "name": "test", "runner_id": runner, "labels": labels, "runner_group_name": group,
        "started_at": format!("2026-12-22T{start}Z"), "completed_at": format!("2026-12-22T{end}Z")
    });
    let next = format!("<{}/repos/me/app/actions/runs/7/jobs?page=2>; rel=\"next\"", server.uri());
    Mock::given(path("/repos/me/app/actions/runs/7/jobs")).and(query_param("page", "2"))
        .respond_with(ResponseTemplate::new(200).insert_header("x-ratelimit-remaining", "900").set_body_json(json!({ "jobs": [
            job(5, &["my-label"], "Default", "11:00:00", "11:01:00"),
            job(6, &["self-hosted", "linux"], "Mine", "11:00:00", "11:02:00"),
            { "id": 8, "name": "skipped", "runner_id": null, "labels": ["ubuntu-latest"], "started_at": "2026-12-22T11:00:00Z", "completed_at": "2026-12-22T11:05:00Z" },
            { "id": 9, "name": "running", "runner_id": 9, "labels": ["ubuntu-latest"], "started_at": "2026-12-22T11:00:00Z", "completed_at": null }
        ]})))
        .with_priority(1).mount(&server).await;
    // A job that passed is listed again, as it was, when only the failed ones ran again.
    Mock::given(path("/repos/me/app/actions/runs/7/jobs")).and(query_param("filter", "all"))
        .respond_with(ResponseTemplate::new(200).insert_header("link", next.as_str()).set_body_json(json!({ "jobs": [
            job(1, &["ubuntu-latest"], "GitHub Actions", "10:00:00", "10:01:30"),
            job(1, &["ubuntu-latest"], "GitHub Actions", "10:00:00", "10:01:30"),
            job(2, &["windows-latest"], "GitHub Actions", "10:00:00", "10:00:10")
        ]})))
        .mount(&server).await;
    let time = |secs, system, own| JobTime { secs, system, own };
    let got = client(&server).job_times("me/app", 7).await.unwrap();
    assert_eq!(got.remaining, 900);
    assert_eq!(got.data, [
        time(90, System::Linux, false), time(10, System::Windows, false), time(60, System::Other, true), time(120, System::Linux, true),
    ]);
}
