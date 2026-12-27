//! What the notifications about runs say.
use crate::domain::alerts::Alert;
use crate::domain::link::Link;
use crate::domain::model::{Conclusion, Run, RunKey, RunStatus};
use crate::domain::pulls::Pull;
use crate::domain::refused::{Refused, Why};
use crate::domain::merge::Target;
use crate::domain::slow::Slow;
use crate::domain::through::{Followed, Summary};
use crate::domain::told::Told;
use crate::ports::Notice;
use chrono::Duration;

pub fn notice(alert: Alert, runs: &[Run]) -> Option<Notice> {
    let find = |key: RunKey| runs.iter().find(|r| r.key() == key);
    Some(match alert {
        Alert::Failed(key) => {
            let run = find(key)?;
            Notice {
                title: format!("{} failed on {}", run.workflow, run.repo),
                body: format!("{}: {}", run.branch, run.commit_message),
                open: Link::Run(key),
                rerun: Some((run.repo.clone(), key)),
            }
        }
        Alert::Recovered(key) => {
            let run = find(key)?;
            Notice {
                title: format!("{} is passing again", run.workflow),
                body: format!("{}: {}", run.repo, run.branch),
                open: Link::Run(key),
                rerun: None,
            }
        }
        Alert::Recoveries { count } => Notice {
            title: format!("{count} workflows are passing again"),
            body: "Open ActPulse to see them.".into(),
            open: Link::Open,
            rerun: None,
        },
        Alert::Summary { failed } => Notice {
            title: format!("{failed} runs failed"),
            body: "Open ActPulse to see them.".into(),
            open: Link::Open,
            rerun: None,
        },
    })
}

/// Runs that GitHub did not start; several share one notification.
pub fn refused(found: &[Refused]) -> Option<Notice> {
    match found {
        [] => None,
        [one] => Some(not_started(&one.run, &one.why)),
        many => Some(Notice {
            title: format!("{} runs did not start", many.len()),
            body: "Open ActPulse to see them.".into(),
            open: Link::Open,
            rerun: None,
        }),
    }
}

/// Pull requests that can be merged; several share one notification.
pub fn ready(found: &[Pull]) -> Option<Notice> {
    let (title, body) = match found {
        [] => return None,
        [one] => {
            ("Ready to merge".into(), format!("{}: {}", short(&one.repo, one.number), one.title))
        }
        many => (format!("{} pull requests are ready to merge", many.len()), "Open ActPulse to see them.".into()),
    };
    Some(Notice { title, body, open: Link::Pulls, rerun: None })
}

/// A pull request without its owner, such as "app #12".
fn short(repo: &str, number: u64) -> String {
    format!("{} #{number}", repo.split('/').next_back().unwrap_or_default())
}

pub fn merged(target: &Target) -> Told {
    Told { title: format!("Merged {} into {}", short(&target.repo, target.number), target.base), body: "Its checks passed.".into(), run: None }
}

pub fn not_merged(target: &Target, why: &str) -> Told {
    Told { title: format!("{} was not merged", short(&target.repo, target.number)), body: why.into(), run: None }
}

pub fn perhaps_merged(target: &Target) -> Told {
    let body = "GitHub gave no clear answer. Look there before you try again.".into();
    Told { title: format!("{} may have been merged", short(&target.repo, target.number)), body, run: None }
}

/// Everything a merge started has ended. It says what passed, not that anything is live.
pub fn through(followed: &Followed, summary: &Summary) -> Told {
    let part = |names: &[String], how| (!names.is_empty()).then(|| format!("{} {how}.", listed(names)));
    let body: Vec<String> = [part(&summary.failed, "failed"), part(&summary.passed, "passed")].into_iter().flatten().collect();
    let failure = if summary.failed.is_empty() { "" } else { ", with a failure" };
    Told { title: format!("{} is through{failure}", short(&followed.repo, followed.number)), body: body.join(" "), run: Some(summary.newest) }
}

/// "A", "A and B", "A, B and C".
fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// `told` as a notification.
pub fn of(told: Told) -> Notice {
    Notice { title: told.title, body: told.body, open: told.run.map_or(Link::Pulls, Link::Run), rerun: None }
}

fn not_started(run: &Run, why: &Why) -> Notice {
    let reason = why.text().unwrap_or("GitHub did not start it".into());
    let stop = if reason.ends_with('…') { "" } else { "." };
    Notice {
        title: format!("{} did not start on {}", run.workflow, run.repo),
        body: format!("{}: {reason}{stop}", run.branch),
        open: Link::Run(run.key()),
        rerun: None,
    }
}

/// A run the user asked about has ended. `why`: GitHub did not start it.
pub fn ended(run: &Run, why: Option<&Why>) -> Notice {
    if let Some(why) = why {
        return not_started(run, why);
    }
    let how = match run.conclusion {
        Some(Conclusion::Success) => "passed",
        Some(Conclusion::Failure) => "failed",
        Some(Conclusion::TimedOut) => "timed out",
        Some(Conclusion::Cancelled) => "was cancelled",
        Some(Conclusion::Skipped) => "was skipped",
        Some(Conclusion::Other) | None => "finished",
    };
    Notice {
        title: format!("{} {how} on {}", run.workflow, run.repo),
        body: format!("{}: after {}", run.branch, span(run.updated_at - run.started_at)),
        open: Link::Run(run.key()),
        rerun: (run.failed() == Some(true)).then(|| (run.repo.clone(), run.key())),
    }
}

/// Runs that take too long; several share one notification.
pub fn slow(found: &[Slow]) -> Option<Notice> {
    let (title, body, open) = match found {
        [] => return None,
        [Slow { run, so_far, usual }] => {
            let (place, so_far) = (format!("{} {}", run.repo, run.branch), span(*so_far));
            let (title, body) = if run.status == RunStatus::Queued {
                (format!("{} has not started yet", run.workflow), format!("{place}: waiting for {so_far}."))
            } else {
                let usual = usual.map(|usual| format!(", usually {}", span(usual))).unwrap_or_default();
                (format!("{} is taking longer than usual", run.workflow), format!("{place}: {so_far} so far{usual}."))
            };
            (title, body, Link::Run(run.key()))
        }
        many => (format!("{} runs are taking longer than usual", many.len()), "Open ActPulse to see them.".into(), Link::Open),
    };
    Some(Notice { title, body, open, rerun: None })
}

fn span(time: Duration) -> String {
    let secs = time.num_seconds().max(0);
    match (secs / 3600, secs / 60 % 60) {
        (0, 0) => format!("{secs} s"),
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::model::{sample::*, Conclusion::*};

    #[test]
    fn a_summary_opens_the_app_without_a_button() {
        let notice = notice(Alert::Summary { failed: 4 }, &[]).unwrap();
        assert_eq!((notice.open, notice.rerun), (Link::Open, None));
    }

    #[test]
    fn every_result_has_its_own_words() {
        let words = [
            (Success, "CI passed on me/app"), (Failure, "CI failed on me/app"), (TimedOut, "CI timed out on me/app"),
            (Cancelled, "CI was cancelled on me/app"), (Skipped, "CI was skipped on me/app"), (Other, "CI finished on me/app"),
        ];
        for (conclusion, title) in words {
            let done = run(1, conclusion, 9);
            let told = ended(&Run { updated_at: done.started_at + Duration::minutes(9), ..done }, None);
            assert_eq!((told.title.as_str(), told.body.as_str(), told.open), (title, "main: after 9 min", Link::Run((1, 1))));
            assert_eq!(told.rerun.is_some(), matches!(conclusion, Failure | TimedOut));
        }
    }

    #[test]
    fn a_run_that_did_not_start_says_why() {
        let one = |why| Refused { run: run(1, Failure, 1), why };
        let title = "CI did not start on me/app";
        for (why, body) in [
            (Why::Billing, "main: payment problem or spending limit."),
            (Why::Said("No runner matches".into()), "main: No runner matches."),
            (Why::Said("Cut off…".into()), "main: Cut off…"),
            (Why::Unknown, "main: GitHub did not start it."),
        ] {
            let told = Notice { title: title.into(), body: body.into(), open: Link::Run((1, 1)), rerun: None };
            assert_eq!(ended(&run(1, Failure, 1), Some(&why)), told);
            assert_eq!(refused(&[one(why)]), Some(told));
        }
        let many = refused(&[one(Why::Billing), one(Why::Billing), one(Why::Unknown)]).unwrap();
        assert_eq!((many.title.as_str(), many.body.as_str(), many.open), ("3 runs did not start", "Open ActPulse to see them.", Link::Open));
        assert_eq!(refused(&[]), None);
    }

    #[test]
    fn ready_pull_requests_open_their_page() {
        let one = Pull {
            repo: "me/app".into(), number: 12, title: "Add login".into(), author: "sam".into(), draft: false,
            head_sha: "abc".into(), base: "main".into(), url: String::new(), updated_at: now(),
        };
        let told = |found: &[Pull]| ready(found).map(|n| (n.title, n.body, n.open, n.rerun));
        assert_eq!(told(std::slice::from_ref(&one)), Some(("Ready to merge".into(), "app #12: Add login".into(), Link::Pulls, None)));
        assert_eq!(told(&[one.clone(), one]), Some(("2 pull requests are ready to merge".into(), "Open ActPulse to see them.".into(), Link::Pulls, None)));
        assert_eq!(told(&[]), None);
    }

    #[test]
    fn a_merge_that_is_through_names_what_failed_first() {
        let followed = Followed { repo: "me/app".into(), number: 12, sha: "abc".into(), since: now() };
        let told = |passed: &[&str], failed: &[&str]| {
            let names = |all: &[&str]| all.iter().map(|n| n.to_string()).collect();
            let told = through(&followed, &Summary { passed: names(passed), failed: names(failed), newest: (3, 1) });
            (told.title, told.body)
        };
        let is = |title: &str, body: &str| (title.to_string(), body.to_string());
        assert_eq!(told(&["CI", "Deploy to VPS"], &[]), is("app #12 is through", "CI and Deploy to VPS passed."));
        assert_eq!(told(&["CI"], &["Deploy to VPS"]), is("app #12 is through, with a failure", "Deploy to VPS failed. CI passed."));
        assert_eq!(told(&["A", "B", "C"], &[]), is("app #12 is through", "A, B and C passed."));
    }

    #[test]
    fn spans_read_well() {
        for (secs, text) in [(-5, "0 s"), (17, "17 s"), (60, "1 min"), (599, "9 min"), (3600, "1 h"), (3900, "1 h 5 min")] {
            assert_eq!(span(Duration::seconds(secs)), text);
        }
    }

    #[test]
    fn a_slow_run_says_how_long_and_what_is_usual() {
        let late = |status, usual| Slow { run: Run { status, ..running(1, 19) }, so_far: Duration::minutes(19), usual };
        let told = |s| slow(&[s]).map(|n| (n.title, n.body, n.open)).unwrap();
        let usual = Some(Duration::minutes(9));
        let title = "CI is taking longer than usual".to_string();
        assert_eq!(told(late(RunStatus::InProgress, usual)), (title.clone(), "me/app main: 19 min so far, usually 9 min.".into(), Link::Run((1, 1))));
        assert_eq!(told(late(RunStatus::InProgress, None)), (title, "me/app main: 19 min so far.".into(), Link::Run((1, 1))));
        assert_eq!(told(late(RunStatus::Queued, usual)), ("CI has not started yet".into(), "me/app main: waiting for 19 min.".into(), Link::Run((1, 1))));
        assert!(slow(&[]).is_none());
    }
}
