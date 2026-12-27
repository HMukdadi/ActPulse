use super::dto;
use crate::domain::costs::JobTime;
use crate::domain::merge::{self, Target, Way};
use crate::domain::model::{Job, Run};
use crate::domain::pulls::{Pull, PullState, Review, LISTED};
use crate::domain::accounts::{Account, RepoAccess};
use crate::domain::runners::Runner;
use crate::domain::trends::History;
use crate::domain::usage::UsageItem;
use crate::ports::{AccountApi, ApiError, Branches, Fetched, Merger, PullSource, HistorySource, JobTimes, RunnerSource, UsageSource, RunControl, RunSource, TokenStore, Workflow, WorkflowStarter};
use async_trait::async_trait;
use chrono::{DateTime, Duration, NaiveDate, Utc};
use reqwest::header::{HeaderMap, ETAG, IF_NONE_MATCH, LINK};
use reqwest::{Method, RequestBuilder, Response, StatusCode};
use serde::de::DeserializeOwned;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

const MAX_PAGES: usize = 10;
const JSON: &str = "application/vnd.github+json";
const RAW: &str = "application/vnd.github.raw+json";

#[derive(Clone)]
struct Cached {
    etag: String,
    body: String,
    next: Option<String>,
    /// When it was last asked for.
    used: DateTime<Utc>,
}

/// Drops the answers not asked for in a day, such as those about commits long gone.
fn forget_old(cache: &mut HashMap<String, Cached>, now: DateTime<Utc>) {
    cache.retain(|_, c| now - c.used < Duration::days(1));
}

struct Page {
    body: String,
    next: Option<String>,
    remaining: u32,
    reset: DateTime<Utc>,
}

pub struct GitHubClient {
    base_url: String,
    tokens: Arc<dyn TokenStore>,
    http: reqwest::Client,
    cache: Mutex<HashMap<String, Cached>>,
}

impl GitHubClient {
    pub fn new(base_url: String, tokens: Arc<dyn TokenStore>) -> Self {
        let http = reqwest::Client::builder()
            .user_agent("actpulse")
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .expect("HTTP client settings are valid");
        Self { base_url, tokens, http, cache: Mutex::default() }
    }

    fn request(&self, method: Method, url: &str, accept: &str) -> Result<RequestBuilder, ApiError> {
        let Some(token) = self.tokens.token() else { return Err(self.tokens.why_none()) };
        Ok(self.http
            .request(method, url)
            .bearer_auth(token)
            .header("accept", accept)
            .header("x-github-api-version", "2022-11-28"))
    }

    /// A list that GitHub splits into pages, read to the end.
    async fn every_page<T: DeserializeOwned>(&self, first: String) -> Result<Vec<T>, ApiError> {
        let mut items = Vec::new();
        for Page { body, .. } in self.pages(first).await? {
            items.extend(parse::<Vec<T>>(&body)?);
        }
        Ok(items)
    }

    async fn pages(&self, first: String) -> Result<Vec<Page>, ApiError> {
        let mut url = Some(first);
        let mut pages = Vec::new();
        for _ in 0..MAX_PAGES {
            let Some(current) = url else { break };
            // Only follow links back to the same API, so the token cannot be sent elsewhere.
            if !current.starts_with(&self.base_url) {
                break;
            }
            let page = self.get(&current).await?;
            url = page.next.clone();
            pages.push(page);
        }
        Ok(pages)
    }

    async fn get(&self, url: &str) -> Result<Page, ApiError> {
        self.get_as(url, JSON).await
    }

    /// Conditional GET: an unchanged answer (304) is served from the cache and costs no quota.
    async fn get_as(&self, url: &str, accept: &str) -> Result<Page, ApiError> {
        let cached = self.cache.lock().unwrap().get(url).cloned();
        let mut request = self.request(Method::GET, url, accept)?;
        if let Some(c) = &cached {
            request = request.header(IF_NONE_MATCH, &c.etag);
        }
        let response = request.send().await.map_err(network_error)?;
        let (remaining, reset) = quota(response.headers());

        if response.status() == StatusCode::NOT_MODIFIED {
            let c = cached.ok_or_else(|| ApiError::Other("unexpected 304".into()))?;
            self.keep(url, Cached { used: Utc::now(), ..c.clone() });
            return Ok(Page { body: c.body, next: c.next, remaining, reset });
        }
        let response = check(response)?;
        let etag = header(response.headers(), ETAG.as_str());
        let next = header(response.headers(), LINK.as_str()).and_then(|l| next_link(&l));
        let body = response.text().await.map_err(network_error)?;
        if let Some(etag) = etag {
            self.keep(url, Cached { etag, body: body.clone(), next: next.clone(), used: Utc::now() });
        }
        Ok(Page { body, next, remaining, reset })
    }

    fn keep(&self, url: &str, answer: Cached) {
        let mut cache = self.cache.lock().unwrap();
        forget_old(&mut cache, answer.used);
        cache.insert(url.to_string(), answer);
    }

    fn change(&self, method: Method, path: &str, body: Option<serde_json::Value>) -> Result<RequestBuilder, ApiError> {
        let request = self.request(method, &format!("{}{path}", self.base_url), JSON)?;
        Ok(match body {
            Some(body) => request.header("content-type", "application/json").body(body.to_string()),
            None => request,
        })
    }

    async fn post(&self, path: String, body: Option<serde_json::Value>) -> Result<(), ApiError> {
        accepted(self.change(Method::POST, &path, body)?.send().await.map_err(network_error)?).await.map(|_| ())
    }
}

/// Whether GitHub did what was asked, or else its reason.
async fn accepted(response: Response) -> Result<Response, ApiError> {
    let status = response.status();
    if ![StatusCode::FORBIDDEN, StatusCode::METHOD_NOT_ALLOWED, StatusCode::CONFLICT, StatusCode::UNPROCESSABLE_ENTITY].contains(&status) {
        return check(response);
    }
    // A 403 can mean a missing permission or, say, a run that is already going again; a 405 or 409
    // says what a merge or a cancel met, and a 422 what is wrong with the request.
    let headers = response.headers().clone();
    let body = response.text().await.unwrap_or_default();
    let message = serde_json::from_str::<dto::Failure>(&body).map(|f| f.message).unwrap_or_default();
    let refusal = if status == StatusCode::FORBIDDEN { forbidden(&headers) } else { ApiError::Other(format!("GitHub answered {}", status.as_u16())) };
    Err(match refusal {
        ApiError::Forbidden | ApiError::Other(_) if !message.is_empty() && !message.contains("not accessible") => {
            ApiError::Other(format!("GitHub refused: {message}"))
        }
        other => other,
    })
}

fn header(headers: &HeaderMap, name: &str) -> Option<String> {
    headers.get(name)?.to_str().ok().map(str::to_string)
}

fn quota(headers: &HeaderMap) -> (u32, DateTime<Utc>) {
    let remaining = header(headers, "x-ratelimit-remaining").and_then(|v| v.parse().ok()).unwrap_or(5000);
    let reset = header(headers, "x-ratelimit-reset")
        .and_then(|v| v.parse().ok())
        .and_then(|secs| DateTime::from_timestamp(secs, 0))
        .unwrap_or_else(|| Utc::now() + Duration::minutes(1));
    (remaining, reset)
}

/// A 403 is a rate limit when the quota is spent or GitHub asks to wait.
fn forbidden(headers: &HeaderMap) -> ApiError {
    let (remaining, mut reset) = quota(headers);
    let retry_after: Option<i64> = header(headers, "retry-after").and_then(|v| v.parse().ok());
    if let Some(secs) = retry_after {
        reset = Utc::now() + Duration::seconds(secs);
    }
    if remaining == 0 || retry_after.is_some() {
        ApiError::RateLimited { reset }
    } else {
        ApiError::Forbidden
    }
}

fn check(response: Response) -> Result<Response, ApiError> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    Err(match status.as_u16() {
        401 => ApiError::Unauthorized,
        429 => {
            let wait = header(response.headers(), "retry-after").and_then(|v| v.parse().ok());
            let reset = wait.map_or_else(|| quota(response.headers()).1, |secs| Utc::now() + Duration::seconds(secs));
            ApiError::RateLimited { reset }
        }
        403 => forbidden(response.headers()),
        404 => ApiError::NotFound,
        410 => ApiError::Gone,
        code => ApiError::Other(format!("GitHub answered {code}")),
    })
}

fn network_error(error: reqwest::Error) -> ApiError {
    if error.is_connect() || error.is_timeout() {
        ApiError::Offline
    } else {
        ApiError::Other(error.without_url().to_string())
    }
}

fn next_link(link: &str) -> Option<String> {
    link.split(',')
        .find(|part| part.contains("rel=\"next\""))
        .and_then(|part| part.split(['<', '>']).nth(1))
        .map(str::to_string)
}

fn parse<T: DeserializeOwned>(body: &str) -> Result<T, ApiError> {
    serde_json::from_str(body).map_err(|e| ApiError::Other(format!("unreadable answer from GitHub: {e}")))
}

#[async_trait]
impl UsageSource for GitHubClient {
    async fn usage(&self, account: &Account, year: i32, month: u32) -> Result<Vec<UsageItem>, ApiError> {
        let url = format!("{}/users/{}/settings/billing/usage?year={year}&month={month}", self.base_url, account.login);
        let report = parse::<dto::UsageReport>(&self.get(&url).await?.body)?;
        Ok(report.items.into_iter().map(UsageItem::from).collect())
    }
}

#[async_trait]
impl RunnerSource for GitHubClient {
    async fn runners(&self, repo: &str) -> Result<Vec<Runner>, ApiError> {
        let url = format!("{}/repos/{repo}/actions/runners?per_page=100", self.base_url);
        let mut runners = Vec::new();
        for Page { body, .. } in self.pages(url).await? {
            runners.extend(parse::<dto::Runners>(&body)?.runners.into_iter().map(Runner::from));
        }
        Ok(runners)
    }
}

#[async_trait]
impl HistorySource for GitHubClient {
    async fn history(&self, repo: &str, since: NaiveDate) -> Result<History, ApiError> {
        let mut url = Some(format!("{}/repos/{repo}/actions/runs?created=>={since}&per_page=100", self.base_url));
        let mut runs = Vec::new();
        for _ in 0..MAX_PAGES {
            // Only follow links back to the same API, so the token cannot be sent elsewhere.
            let Some(current) = url.take().filter(|u| u.starts_with(&self.base_url)) else { break };
            let page = self.get(&current).await?;
            // Large, and the date in the address changes daily: not worth keeping.
            self.cache.lock().unwrap().remove(&current);
            runs.extend(parse::<dto::Runs>(&page.body)?.workflow_runs.into_iter().map(|r| r.into_run(repo)));
            url = page.next;
        }
        Ok(History { runs, capped: url.is_some() })
    }
}

#[async_trait]
impl JobTimes for GitHubClient {
    async fn job_times(&self, repo: &str, run_id: u64) -> Result<Fetched<Vec<JobTime>>, ApiError> {
        let url = format!("{}/repos/{repo}/actions/runs/{run_id}/jobs?filter=all&per_page=100", self.base_url);
        let pages = self.pages(url.clone()).await?;
        // Asked for once, so not worth keeping.
        self.cache.lock().unwrap().remove(&url);
        let mut seen = HashSet::new();
        let mut times = Vec::new();
        let (mut remaining, mut reset) = (u32::MAX, DateTime::UNIX_EPOCH);
        for page in pages {
            (remaining, reset) = (page.remaining, page.reset);
            times.extend(parse::<dto::Jobs>(&page.body)?.jobs.iter().filter(|job| seen.insert(job.mark())).filter_map(dto::JobDto::time));
        }
        Ok(Fetched { data: times, remaining, reset })
    }
}

#[async_trait]
impl RunSource for GitHubClient {
    async fn runs(&self, repo: &str) -> Result<Fetched<Vec<Run>>, ApiError> {
        let page = self.get(&format!("{}/repos/{repo}/actions/runs?per_page=50", self.base_url)).await?;
        let data = parse::<dto::Runs>(&page.body)?.workflow_runs.into_iter().map(|r| r.into_run(repo)).collect();
        Ok(Fetched { data, remaining: page.remaining, reset: page.reset })
    }

    async fn run(&self, repo: &str, run_id: u64) -> Result<Run, ApiError> {
        let page = self.get(&format!("{}/repos/{repo}/actions/runs/{run_id}", self.base_url)).await?;
        Ok(parse::<dto::RunDto>(&page.body)?.into_run(repo))
    }

    async fn jobs(&self, repo: &str, run_id: u64) -> Result<Vec<Job>, ApiError> {
        let url = format!("{}/repos/{repo}/actions/runs/{run_id}/jobs?filter=latest&per_page=100", self.base_url);
        let mut jobs = Vec::new();
        for Page { body, .. } in self.pages(url).await? {
            jobs.extend(parse::<dto::Jobs>(&body)?.jobs.into_iter().map(Job::from));
        }
        Ok(jobs)
    }

    async fn job_log(&self, repo: &str, job_id: u64) -> Result<String, ApiError> {
        // reqwest drops the authorization header when the redirect leaves the host.
        let url = format!("{}/repos/{repo}/actions/jobs/{job_id}/logs", self.base_url);
        let response = self.request(Method::GET, &url, JSON)?.send().await.map_err(network_error)?;
        check(response)?.text().await.map_err(network_error)
    }

    async fn refusal(&self, repo: &str, job_id: u64) -> Result<Option<String>, ApiError> {
        // A job is also a check run, under the same number.
        let page = self.get(&format!("{}/repos/{repo}/check-runs/{job_id}/annotations", self.base_url)).await?;
        Ok(parse::<Vec<dto::Annotation>>(&page.body)?.into_iter().find_map(dto::Annotation::failure))
    }
}

#[async_trait]
impl PullSource for GitHubClient {
    async fn open_pulls(&self, repo: &str) -> Result<Vec<Pull>, ApiError> {
        let url = format!("{}/repos/{repo}/pulls?state=open&sort=updated&direction=desc&per_page={LISTED}", self.base_url);
        let page = self.get(&url).await?;
        Ok(parse::<Vec<dto::PullDto>>(&page.body)?.into_iter().map(|p| p.into_pull(repo)).collect())
    }

    async fn reviews(&self, repo: &str, number: u64) -> Result<Vec<Review>, ApiError> {
        let first = format!("{}/repos/{repo}/pulls/{number}/reviews?per_page=100", self.base_url);
        Ok(self.every_page::<dto::ReviewDto>(first).await?.into_iter().map(Review::from).collect())
    }

    async fn state(&self, repo: &str, number: u64) -> Result<PullState, ApiError> {
        let page = self.get(&format!("{}/repos/{repo}/pulls/{number}", self.base_url)).await?;
        Ok(parse::<dto::Mergeable>(&page.body)?.into())
    }

    async fn runs_of(&self, repo: &str, sha: &str) -> Result<Vec<Run>, ApiError> {
        let page = self.get(&format!("{}/repos/{repo}/actions/runs?head_sha={sha}&per_page=100", self.base_url)).await?;
        Ok(parse::<dto::Runs>(&page.body)?.workflow_runs.into_iter().map(|r| r.into_run(repo)).collect())
    }
}

#[async_trait]
impl Merger for GitHubClient {
    async fn way(&self, repo: &str) -> Result<Way, ApiError> {
        let about = self.get(&format!("{}/repos/{repo}", self.base_url)).await?;
        let rules = parse::<dto::RepoDetails>(&about.body)?;
        Ok(merge::way(rules.allow_squash_merge, rules.allow_merge_commit, rules.allow_rebase_merge))
    }

    async fn merge(&self, target: &Target, way: Way) -> Result<Option<String>, ApiError> {
        let path = format!("/repos/{}/pulls/{}/merge", target.repo, target.number);
        let body = serde_json::json!({ "sha": target.sha, "merge_method": way });
        let sent = self.change(Method::PUT, &path, Some(body))?.send().await;
        // Only without a connection is it certain that nothing was merged.
        let response = sent.map_err(|error| if error.is_connect() { ApiError::Offline } else { ApiError::Unclear })?;
        if response.status().is_server_error() {
            return Err(ApiError::Unclear);
        }
        let merged = accepted(response).await?;
        // It was merged, whatever the rest of the answer says.
        Ok(merged.json::<dto::Merged>().await.ok().and_then(|m| m.sha))
    }
}

#[async_trait]
impl AccountApi for GitHubClient {
    async fn whoami(&self) -> Result<String, ApiError> {
        let page = self.get(&format!("{}/user", self.base_url)).await?;
        Ok(parse::<dto::User>(&page.body)?.login)
    }

    async fn repo_access(&self) -> Result<Vec<RepoAccess>, ApiError> {
        let first = format!("{}/user/repos?per_page=100&sort=pushed", self.base_url);
        Ok(self.every_page::<dto::Repo>(first).await?.into_iter().map(RepoAccess::from).collect())
    }
}

#[async_trait]
impl RunControl for GitHubClient {
    async fn rerun_failed(&self, repo: &str, run_id: u64) -> Result<(), ApiError> {
        self.post(format!("/repos/{repo}/actions/runs/{run_id}/rerun-failed-jobs"), None).await
    }

    async fn rerun_all(&self, repo: &str, run_id: u64) -> Result<(), ApiError> {
        self.post(format!("/repos/{repo}/actions/runs/{run_id}/rerun"), None).await
    }

    async fn cancel(&self, repo: &str, run_id: u64) -> Result<(), ApiError> {
        self.post(format!("/repos/{repo}/actions/runs/{run_id}/cancel"), None).await
    }
}

#[async_trait]
impl WorkflowStarter for GitHubClient {
    async fn workflows(&self, repo: &str) -> Result<Vec<Workflow>, ApiError> {
        let first = format!("{}/repos/{repo}/actions/workflows?per_page=100", self.base_url);
        let mut all = Vec::new();
        for Page { body, .. } in self.pages(first).await? {
            all.extend(parse::<dto::Workflows>(&body)?.workflows);
        }
        Ok(all.into_iter().filter(dto::WorkflowDto::has_a_file).map(Workflow::from).collect())
    }

    async fn workflow_file(&self, repo: &str, path: &str, branch: &str) -> Result<String, ApiError> {
        // Added piece by piece and escaped, so no name can change the request.
        let mut url = reqwest::Url::parse(&self.base_url).map_err(|e| ApiError::Other(e.to_string()))?;
        url.path_segments_mut()
            .map_err(|()| ApiError::Other("unusable API address".into()))?
            .pop_if_empty()
            .push("repos")
            .extend(repo.split('/'))
            .push("contents")
            .extend(path.split('/'));
        url.query_pairs_mut().append_pair("ref", branch);
        Ok(self.get_as(url.as_str(), RAW).await?.body)
    }

    async fn branches(&self, repo: &str) -> Result<Branches, ApiError> {
        let about = self.get(&format!("{}/repos/{repo}", self.base_url)).await?;
        let default = parse::<dto::RepoDetails>(&about.body)?.default_branch;
        let first = format!("{}/repos/{repo}/branches?per_page=100", self.base_url);
        let names = self.every_page::<dto::Branch>(first).await?.into_iter().map(|b| b.name).collect();
        Ok(Branches { default, names })
    }

    async fn environments(&self, repo: &str) -> Result<Vec<String>, ApiError> {
        let first = format!("{}/repos/{repo}/environments?per_page=100", self.base_url);
        let mut names = Vec::new();
        for Page { body, .. } in self.pages(first).await? {
            names.extend(parse::<dto::Environments>(&body)?.environments.into_iter().map(|e| e.name));
        }
        Ok(names)
    }

    async fn dispatch(&self, repo: &str, workflow_id: u64, branch: &str, inputs: &[(String, String)]) -> Result<(), ApiError> {
        let inputs: serde_json::Map<_, _> = inputs.iter().map(|(k, v)| (k.clone(), v.clone().into())).collect();
        let body = serde_json::json!({ "ref": branch, "inputs": inputs });
        self.post(format!("/repos/{repo}/actions/workflows/{workflow_id}/dispatches"), Some(body)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_not_asked_for_in_a_day_are_dropped() {
        let now = Utc::now();
        let entry = |hours| Cached { etag: String::new(), body: String::new(), next: None, used: now - Duration::hours(hours) };
        let mut cache = HashMap::from([("old".to_string(), entry(25)), ("new".to_string(), entry(23))]);
        forget_old(&mut cache, now);
        assert_eq!(cache.keys().collect::<Vec<_>>(), ["new"]);
    }
}
