//! Failed runs whose jobs GitHub never started.
use crate::domain::alerts::Mutes;
use crate::domain::model::{Job, Run};
use chrono::{DateTime, Utc};
use std::collections::HashMap;

/// Longest reason shown, in characters.
const LONGEST: usize = 120;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    /// A failed payment, or the spending limit.
    Billing,
    /// GitHub's own words.
    Said(String),
    Unknown,
}

impl Why {
    pub fn read(message: Option<&str>) -> Why {
        let said = message.unwrap_or_default().trim();
        let lower = said.to_lowercase();
        if lower.contains("payments") || lower.contains("spending limit") {
            return Why::Billing;
        }
        let line = said.lines().next().unwrap_or_default();
        let sentence = line.split(". ").next().unwrap_or_default().trim_end_matches('.');
        match sentence.chars().count() {
            0 => Why::Unknown,
            n if n <= LONGEST => Why::Said(sentence.into()),
            _ => Why::Said(sentence.chars().take(LONGEST - 1).chain(['…']).collect()),
        }
    }

    pub fn text(&self) -> Option<String> {
        match self {
            Why::Billing => Some("payment problem or spending limit".into()),
            Why::Said(text) => Some(text.clone()),
            Why::Unknown => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Refused {
    pub run: Run,
    pub why: Why,
}

fn owner(repo: &str) -> &str {
    repo.split('/').next().unwrap_or(repo)
}

impl Refused {
    /// What the cause is noted under: billing stops every repository of an owner. A repository by
    /// itself stands for a cause without a reason.
    fn cause(&self, told: &Refusing) -> String {
        let repo = &self.run.repo;
        let said = format!("{repo} said");
        match self.why {
            Why::Billing => owner(repo).into(),
            Why::Said(_) => said,
            // Most likely the one told before.
            Why::Unknown if told.contains_key(&said) => said,
            Why::Unknown => repo.clone(),
        }
    }
}

/// The first failed job, when no failed job ran a step.
pub fn refused_job(jobs: &[Job]) -> Option<u64> {
    let mut failed = jobs.iter().filter(|j| j.failed);
    let first = failed.next().filter(|j| !j.ran)?;
    failed.all(|j| !j.ran).then_some(first.id)
}

/// The causes told, by what they are noted under, each with the start of the
/// last refused run of every workflow it stopped.
pub type Refusing = HashMap<String, HashMap<u64, DateTime<Utc>>>;

/// Adds a refusal the user knows of. A cause noted before its reason could be read moves to where
/// that reason belongs.
pub fn note(told: &mut Refusing, refused: &Refused) {
    let cause = refused.cause(told);
    let earlier = if cause == refused.run.repo { None } else { told.remove(&refused.run.repo) };
    let stopped = told.entry(cause).or_default();
    for (workflow, started) in earlier.into_iter().flatten().chain([(refused.run.workflow_id, refused.run.started_at)]) {
        let last = stopped.entry(workflow).or_insert(started);
        *last = started.max(*last);
    }
}

/// Those to tell now. One cause is told once, until a workflow it stopped passes: others may run
/// free of charge or on the user's own runner, and say nothing about it.
pub fn untold(refused: Vec<Refused>, told: &mut Refusing, runs: &[Run], mutes: &Mutes, quiet: bool) -> Vec<Refused> {
    let passed = |stopped: &HashMap<u64, DateTime<Utc>>| {
        runs.iter().any(|r| r.failed() == Some(false) && stopped.get(&r.workflow_id).is_some_and(|last| r.started_at > *last))
    };
    told.retain(|_, stopped| !passed(stopped));
    let heard: Vec<Refused> = refused
        .into_iter()
        .filter(|r| !quiet && !mutes.repos.contains(&r.run.repo) && !mutes.workflows.contains(&r.run.workflow_id))
        .collect();
    let before = told.clone();
    heard.iter().for_each(|r| note(told, r));
    heard.into_iter().filter(|r| !before.contains_key(&r.run.repo) && !before.contains_key(&r.cause(&before))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::model::{sample::*, Conclusion::*};
    use std::collections::HashSet;

    const BILLING: &str = "The job was not started because recent account payments have failed or your spending limit needs to be increased. Please check the 'Billing & plans' section in your settings";

    fn job(id: u64, failed: bool, ran: bool) -> Job {
        Job { id, name: "test".into(), failed, failed_step: None, ran }
    }
    fn refused(repo: &str, id: u64, mins_ago: i64, why: Why) -> Refused {
        Refused { run: Run { repo: repo.into(), ..run(id, Failure, mins_ago) }, why }
    }
    fn ids(told: Vec<Refused>) -> Vec<u64> {
        told.into_iter().map(|r| r.run.id).collect()
    }

    #[test]
    fn failed_jobs_without_steps_were_refused() {
        assert_eq!(refused_job(&[job(1, false, false), job(2, true, false), job(3, true, false)]), Some(2));
    }

    #[test]
    fn one_failed_job_that_ran_is_a_real_failure() {
        assert_eq!(refused_job(&[job(1, true, false), job(2, true, true)]), None);
    }

    #[test]
    fn a_passed_first_job_does_not_hide_a_refused_second() {
        assert_eq!(refused_job(&[job(1, false, true), job(2, true, false)]), Some(2));
    }

    #[test]
    fn no_failed_job_is_no_refusal() {
        assert_eq!(refused_job(&[]), None);
        assert_eq!(refused_job(&[job(1, false, false)]), None);
    }

    #[test]
    fn reads_githubs_billing_message() {
        assert_eq!(Why::read(Some(BILLING)), Why::Billing);
        assert_eq!(Why::read(Some("Your SPENDING LIMIT is reached")), Why::Billing);
        assert_eq!(Why::Billing.text().as_deref(), Some("payment problem or spending limit"));
    }

    #[test]
    fn another_message_is_shortened() {
        let said = |text: &str| Why::read(Some(text)).text();
        assert_eq!(said("No runner matches v1.2 labels. Add one.\nMore").as_deref(), Some("No runner matches v1.2 labels"));
        let long = said(&"é".repeat(300)).unwrap();
        assert_eq!((long.chars().count(), long.ends_with('…')), (120, true));
        assert_eq!((said("  "), Why::read(None).text()), (None, None));
    }

    #[test]
    fn billing_is_told_once_for_all_repos_of_an_owner() {
        let mut told = HashMap::new();
        let mut tell = |refused| ids(untold(refused, &mut told, &[], &Mutes::default(), false));
        // Found together, they are told together.
        assert_eq!(tell(vec![refused("me/a", 1, 9, Why::Billing), refused("me/b", 2, 8, Why::Billing)]), [1, 2]);
        assert!(tell(vec![refused("me/b", 3, 5, Why::Billing)]).is_empty());
        assert_eq!(tell(vec![refused("work/a", 4, 5, Why::Billing)]), [4]);
    }

    #[test]
    fn another_reason_is_told_per_repo() {
        let mut told = HashMap::new();
        let mut tell = |refused| ids(untold(refused, &mut told, &[], &Mutes::default(), false));
        assert_eq!(tell(vec![refused("me/a", 1, 9, Why::Unknown)]), [1]);
        assert_eq!(tell(vec![refused("me/b", 2, 8, Why::Said("No runner".into()))]), [2]);
        assert!(tell(vec![refused("me/a", 3, 5, Why::Unknown)]).is_empty());
    }

    #[test]
    fn a_reason_found_later_is_not_told_again() {
        let mut told = HashMap::new();
        let mut tell = |refused| ids(untold(refused, &mut told, &[], &Mutes::default(), false));
        assert_eq!(tell(vec![refused("me/a", 1, 9, Why::Unknown)]), [1]);
        assert!(tell(vec![refused("me/a", 2, 8, Why::Billing)]).is_empty());
        // From now on it concerns every repository of the owner.
        assert!(tell(vec![refused("me/b", 3, 7, Why::Billing)]).is_empty());
    }

    #[test]
    fn a_new_reason_is_told_although_another_was_told_before() {
        let mut told = HashMap::new();
        let mut tell = |refused| ids(untold(refused, &mut told, &[], &Mutes::default(), false));
        let no_runner = || Why::Said("No runner".into());
        assert_eq!(tell(vec![refused("me/a", 1, 9, no_runner())]), [1]);
        // It may be the same cause, with a reason that could not be read this time.
        assert!(tell(vec![refused("me/a", 2, 8, Why::Unknown)]).is_empty());
        assert_eq!(tell(vec![refused("me/a", 3, 7, Why::Billing)]), [3]);
        assert!(tell(vec![refused("me/a", 4, 6, no_runner())]).is_empty());
        assert!(tell(vec![refused("me/b", 5, 5, Why::Billing)]).is_empty());
    }

    #[test]
    fn a_pass_still_ends_a_cause_whose_reason_came_later() {
        let mut told = HashMap::new();
        let mut tell = |refused, runs: &[Run]| ids(untold(refused, &mut told, runs, &Mutes::default(), false));
        let other = Refused { run: Run { workflow_id: 2, ..run(2, Failure, 8) }, why: Why::Billing };
        tell(vec![refused("me/app", 1, 9, Why::Unknown)], &[]);
        tell(vec![other], &[]);
        assert_eq!(tell(vec![refused("me/app", 4, 1, Why::Billing)], &[run(3, Success, 5)]), [4]);
    }

    #[test]
    fn told_again_after_a_pass() {
        let mut told = HashMap::new();
        untold(vec![refused("me/app", 1, 9, Why::Billing)], &mut told, &[], &Mutes::default(), false);
        untold(vec![], &mut told, &[run(2, Success, 5)], &Mutes::default(), false);
        assert_eq!(ids(untold(vec![refused("me/app", 3, 1, Why::Billing)], &mut told, &[run(2, Success, 5)], &Mutes::default(), false)), [3]);
    }

    #[test]
    fn a_pass_of_any_stopped_workflow_ends_the_cause() {
        let mut told = HashMap::new();
        let deploy = |id, mins_ago, conclusion| Run { workflow_id: 2, ..run(id, conclusion, mins_ago) };
        let mut tell = |refused, runs: &[Run]| ids(untold(refused, &mut told, runs, &Mutes::default(), false));
        assert_eq!(tell(vec![refused("me/app", 1, 9, Why::Billing)], &[]), [1]);
        // Known already, but its workflow counts from now on.
        assert!(tell(vec![Refused { run: deploy(2, 7, Failure), why: Why::Billing }], &[deploy(3, 8, Success)]).is_empty());
        assert_eq!(tell(vec![refused("me/app", 5, 1, Why::Billing)], &[deploy(4, 3, Success)]), [5]);
    }

    #[test]
    fn an_older_pass_does_not_count() {
        let mut told = HashMap::new();
        let others = [run(2, Success, 20), Run { repo: "work/app".into(), workflow_id: 7, ..run(4, Success, 1) }, run(5, Cancelled, 1)];
        untold(vec![refused("me/app", 1, 9, Why::Billing)], &mut told, &others, &Mutes::default(), false);
        assert!(untold(vec![refused("me/app", 3, 1, Why::Billing)], &mut told, &others, &Mutes::default(), false).is_empty());
    }

    #[test]
    fn muted_or_quiet_ones_are_not_noted_as_told() {
        let mut told = HashMap::new();
        let muted = Mutes { repos: HashSet::from(["me/a".to_string()]), workflows: HashSet::new() };
        assert!(untold(vec![refused("me/a", 1, 9, Why::Billing)], &mut told, &[], &muted, false).is_empty());
        assert!(untold(vec![refused("me/b", 2, 9, Why::Billing)], &mut told, &[], &muted, true).is_empty());
        assert_eq!(ids(untold(vec![refused("me/b", 3, 5, Why::Billing)], &mut told, &[], &muted, false)), [3]);
    }
}
