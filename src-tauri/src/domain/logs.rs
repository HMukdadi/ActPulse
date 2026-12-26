//! Cuts the failing part out of a job log, and words it for an AI coder.

const FALLBACK_LINES: usize = 100;
const MAX_LINES: usize = 200;

/// A step's output starts at its "##[group]Run ..." line and, when it fails, ends at its
/// "##[error]" line. Take the named step, or else the step holding the last error, since earlier
/// errors may be ones the workflow tolerates. Without such a boundary, take the end of the log
/// plus any earlier error lines.
pub fn failed_excerpt(log: &str, failed_step: Option<&str>) -> String {
    let lines: Vec<String> = log.lines().map(clean).collect();
    let starts_step = |line: &String| line.starts_with("##[group]Run ");
    let is_error = |line: &String| line.starts_with("##[error]");
    let named = failed_step.and_then(|step| lines.iter().position(|l| l.strip_prefix("##[group]") == Some(step)));

    let section = match named {
        Some(start) => {
            let next = lines[start + 1..].iter().position(starts_step).map_or(lines.len(), |n| start + 1 + n);
            let end = lines[start..next].iter().rposition(is_error).map_or(next, |n| start + n + 1);
            Some((start, end))
        }
        None => lines.iter().rposition(is_error).and_then(|at| {
            lines[..at].iter().rposition(starts_step).map(|start| (start, at + 1))
        }),
    };

    let mut picked: Vec<&String> = match section {
        Some((start, end)) => lines[start..end].iter().collect(),
        None => {
            let tail = lines.len().saturating_sub(FALLBACK_LINES);
            lines[..tail].iter().filter(|l| is_error(l)).chain(&lines[tail..]).collect()
        }
    };
    // The error is at the end, so trim from the front.
    picked.drain(..picked.len().saturating_sub(MAX_LINES));
    picked.iter().map(|l| l.as_str()).collect::<Vec<_>>().join("\n")
}

/// Removes the byte order mark, GitHub's timestamp and terminal color codes.
fn clean(line: &str) -> String {
    let line = line.trim_start_matches('\u{feff}');
    let line = match line.split_once(' ') {
        Some((stamp, rest)) if chrono::DateTime::parse_from_rfc3339(stamp).is_ok() => rest,
        _ => line,
    };
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // An escape sequence ends at its first letter.
            chars.by_ref().find(char::is_ascii_alphabetic);
        } else {
            out.push(c);
        }
    }
    out
}

#[derive(Debug)]
pub struct JobLog {
    pub name: String,
    pub text: String,
}

/// Every job's log under its own heading.
pub fn full_text(jobs: &[JobLog]) -> String {
    let body = |job: &JobLog| job.text.lines().map(clean).collect::<Vec<_>>().join("\n");
    jobs.iter().map(|job| format!("== {} ==\n{}", job.name, body(job))).collect::<Vec<_>>().join("\n\n")
}

/// The last `max` lines, and how many came before them.
pub fn last_lines(text: &str, max: usize) -> (String, usize) {
    let lines: Vec<&str> = text.lines().collect();
    let hidden = lines.len().saturating_sub(max);
    (lines[hidden..].join("\n"), hidden)
}

/// "<repo>-<workflow>-<run>.log", with what Windows refuses replaced. `copy` counts from 1.
pub fn log_file_name(repo: &str, workflow: &str, run_id: u64, copy: u32) -> String {
    let name = repo.rsplit('/').next().unwrap_or(repo);
    let stem: String = format!("{name}-{workflow}-{run_id}")
        .chars()
        .map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '-' } else { c })
        .collect();
    if copy > 1 { format!("{stem} ({copy}).log") } else { format!("{stem}.log") }
}

pub struct PromptContext<'a> {
    pub repo: &'a str,
    pub branch: &'a str,
    pub workflow: &'a str,
    pub step: Option<&'a str>,
    pub commit: &'a str,
}

pub fn ai_prompt(ctx: &PromptContext, excerpt: &str) -> String {
    format!(
        "This GitHub Actions run failed. Find the cause and tell me how to fix it.\n\n\
         Repo: {}\nBranch: {}\nWorkflow: {}\nFailed step: {}\nCommit: {}\n\nError:\n```\n{}\n```\n",
        ctx.repo, ctx.branch, ctx.workflow, ctx.step.unwrap_or("unknown"), ctx.commit, excerpt,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("../../tests/fixtures/failed-job.log");

    #[test]
    fn excerpt_from_fixture_contains_error_line_and_not_setup_step() {
        for step in [Some("Run npm test"), Some("Unit tests"), None] {
            let out = failed_excerpt(FIXTURE, step);
            assert!(out.contains("AssertionError: expected 401 to be 200"), "{out}");
            assert!(out.contains("exit code 1"), "{out}");
            assert!(!out.contains("Syncing repository") && !out.contains("added 100 packages"), "{out}");
            assert!(!out.contains("uploading"), "{out}");
        }
    }

    #[test]
    fn unknown_step_falls_back_to_last_100_lines_plus_error_lines() {
        let mut log = String::from("##[error]early problem\n");
        for i in 0..300 {
            log.push_str(&format!("line {i}\n"));
        }
        let out = failed_excerpt(&log, Some("Deploy"));
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 101);
        assert_eq!((lines[0], lines[1], lines[100]), ("##[error]early problem", "line 200", "line 299"));
    }

    #[test]
    fn timestamps_and_ansi_codes_are_removed() {
        let out = failed_excerpt(FIXTURE, None);
        assert!(!out.contains("2026-12-22T") && !out.contains('\u{1b}') && !out.contains('\u{feff}'), "{out}");
        assert!(out.contains(" FAIL  src/login.test.ts"), "{out}");
    }

    #[test]
    fn excerpt_is_at_most_200_lines() {
        let log = "##[error]boom\n".repeat(500);
        assert_eq!(failed_excerpt(&log, None).lines().count(), 200);
    }

    #[test]
    fn empty_log_gives_empty_excerpt() {
        assert_eq!(failed_excerpt("", Some("Run tests")), "");
    }

    #[test]
    fn prompt_starts_with_the_fixed_line() {
        let ctx = PromptContext { repo: "me/app", branch: "main", workflow: "CI", step: Some("Run tests"), commit: "fix login" };
        let out = ai_prompt(&ctx, "boom");
        assert!(out.starts_with("This GitHub Actions run failed. Find the cause and tell me how to fix it."));
        for part in ["Repo: me/app", "Branch: main", "Workflow: CI", "Failed step: Run tests", "Commit: fix login", "Error:", "boom"] {
            assert!(out.contains(part), "{part}\n{out}");
        }
    }

    #[test]
    fn a_custom_named_step_after_a_tolerated_error_is_the_one_copied() {
        let log = "##[group]Run optional\n##[error]ignored problem\n##[group]Run make test\nreal reason\n##[error]Process completed with exit code 2.\nPost job cleanup.\n";
        let out = failed_excerpt(log, Some("Unit tests"));
        assert!(out.contains("real reason") && out.contains("exit code 2"), "{out}");
        assert!(!out.contains("ignored problem") && !out.contains("cleanup"), "{out}");
    }

    #[test]
    fn a_long_cleanup_cannot_push_the_error_out() {
        let log = format!("##[group]Run make\n##[error]boom\n{}", "tidying\n".repeat(500));
        assert!(failed_excerpt(&log, None).ends_with("##[error]boom"));
    }

    #[test]
    fn a_named_step_keeps_all_of_its_errors() {
        let log = "##[group]Run make test\n##[error]a.ts wrong\n##[error]b.ts wrong\n##[error]Process completed with exit code 2.\nPost job cleanup.\n";
        let out = failed_excerpt(log, Some("Run make test"));
        assert!(out.contains("a.ts") && out.contains("b.ts") && out.contains("exit code 2"), "{out}");
        assert!(!out.contains("cleanup"), "{out}");
    }

    #[test]
    fn full_text_heads_each_job_and_strips_timestamps_and_colours() {
        let jobs = [
            JobLog { name: "build".into(), text: "2026-12-22T10:00:00.0000000Z \u{1b}[32mok\u{1b}[0m\n".into() },
            JobLog { name: "test".into(), text: "boom".into() },
        ];
        assert_eq!(full_text(&jobs), "== build ==\nok\n\n== test ==\nboom");
    }

    #[test]
    fn last_lines_keeps_the_end_and_counts_the_rest() {
        assert_eq!(last_lines("a\nb\nc", 2), ("b\nc".to_string(), 1));
        assert_eq!(last_lines("a\nb", 5), ("a\nb".to_string(), 0));
    }

    #[test]
    fn log_file_names_are_safe_on_windows() {
        assert_eq!(log_file_name("me/app", "Build: A/B?", 7, 1), "app-Build- A-B--7.log");
        assert_eq!(log_file_name("me/app", "CI", 7, 2), "app-CI-7 (2).log");
    }
}
