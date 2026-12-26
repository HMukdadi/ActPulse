//! What the notifications about runs say.
use crate::domain::alerts::Alert;
use crate::domain::link::Link;
use crate::domain::model::{Conclusion, Run, RunKey, RunStatus};
use crate::domain::slow::Slow;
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

/// A run the user asked about has ended.
pub fn ended(run: &Run) -> Notice {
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
            let told = ended(&Run { updated_at: done.started_at + Duration::minutes(9), ..done });
            assert_eq!((told.title.as_str(), told.body.as_str(), told.open), (title, "main: after 9 min", Link::Run((1, 1))));
            assert_eq!(told.rerun.is_some(), matches!(conclusion, Failure | TimedOut));
        }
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
