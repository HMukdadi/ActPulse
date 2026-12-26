//! Whether Windows opens this app for an `actpulse://` link. The installer asks for that, but
//! security software can refuse it without the installer noticing.
use std::path::Path;
use windows_registry::CLASSES_ROOT;

/// Read each time: installing again can put it right while the app runs.
pub fn opens_this_app() -> bool {
    let command = CLASSES_ROOT.open(r"actpulse\shell\open\command").and_then(|key| key.get_string(""));
    match (command, std::env::current_exe()) {
        (Ok(command), Ok(exe)) => starts(&command, &exe),
        _ => false,
    }
}

fn starts(command: &str, exe: &Path) -> bool {
    command.eq_ignore_ascii_case(&format!(r#""{}" "%1""#, exe.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_command_that_starts_this_app_with_the_link_counts() {
        let exe = Path::new(r"C:\Apps\ActPulse.exe");
        assert!(starts(r#""C:\Apps\ActPulse.exe" "%1""#, exe));
        assert!(starts(r#""c:\apps\actpulse.EXE" "%1""#, exe));
        assert!(!starts("", exe));
        assert!(!starts(r#""C:\Old\ActPulse.exe" "%1""#, exe));
        assert!(!starts(r#""C:\Apps\ActPulse.exe""#, exe));
    }
}
