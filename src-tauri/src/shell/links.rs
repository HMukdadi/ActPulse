//! What to do with a link the app was opened with.
use crate::domain::link::Link;
use crate::domain::model::RunKey;
use std::sync::Mutex;

/// Holds links that arrive while the app is still starting: a second click can be delivered
/// before there is anything to act on it.
pub struct Inbox(Mutex<Option<Vec<Link>>>);

impl Default for Inbox {
    fn default() -> Self {
        Self(Mutex::new(Some(Vec::new())))
    }
}

impl Inbox {
    /// Gives the link back when it can be acted on now, and keeps it otherwise.
    pub fn arrive(&self, link: Link) -> Option<Link> {
        match self.0.lock().unwrap().as_mut() {
            Some(waiting) => {
                waiting.push(link);
                None
            }
            None => Some(link),
        }
    }

    /// The app has started: gives what was kept, and keeps nothing from now on.
    pub fn open(&self) -> Vec<Link> {
        self.0.lock().unwrap().take().unwrap_or_default()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    ShowWindow,
    ShowInsights,
    ShowPulls,
    ShowRun(RunKey),
    Rerun { repo: String, run: RunKey },
}

/// `spend` says whether a re-run code is ours and unused. Without that the run is only shown.
pub fn step(link: Link, spend: impl FnOnce(RunKey, &str) -> bool) -> Step {
    match link {
        Link::Open => Step::ShowWindow,
        Link::Insights => Step::ShowInsights,
        Link::Pulls => Step::ShowPulls,
        Link::Run(run) => Step::ShowRun(run),
        Link::Rerun { repo, run, code } if spend(run, &code) => Step::Rerun { repo, run },
        Link::Rerun { run, .. } => Step::ShowRun(run),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_waits_until_the_app_has_started() {
        let inbox = Inbox::default();
        assert_eq!(inbox.arrive(Link::Insights), None);
        assert_eq!(inbox.arrive(Link::Run((7, 2))), None);
        assert_eq!(inbox.open(), [Link::Insights, Link::Run((7, 2))]);
        assert_eq!(inbox.arrive(Link::Open), Some(Link::Open));
        assert!(inbox.open().is_empty());
    }

    #[test]
    fn only_an_accepted_code_starts_a_rerun() {
        let link = || Link::Rerun { repo: "me/app".into(), run: (7, 2), code: "0af9".into() };
        assert_eq!(step(link(), |run, code| run == (7, 2) && code == "0af9"), Step::Rerun { repo: "me/app".into(), run: (7, 2) });
        assert_eq!(step(link(), |_, _| false), Step::ShowRun((7, 2)));
    }

    #[test]
    fn other_links_only_show_something() {
        let never = |_: RunKey, _: &str| -> bool { panic!("no code to spend") };
        assert_eq!(step(Link::Open, never), Step::ShowWindow);
        assert_eq!(step(Link::Insights, never), Step::ShowInsights);
        assert_eq!(step(Link::Pulls, never), Step::ShowPulls);
        assert_eq!(step(Link::Run((7, 2)), never), Step::ShowRun((7, 2)));
    }
}
