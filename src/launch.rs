//! Running a game's launch command.

use std::io;
use std::path::Path;
use std::process::Command;

/// How a launch command will be run.
#[derive(Debug, PartialEq, Eq)]
pub enum LaunchTarget<'a> {
    /// A URL such as `steam://rungameid/620`, or a non-program file: handed to
    /// the operating system's default handler.
    Open(&'a str),
    /// An existing executable: started directly, from its own folder (many games
    /// expect that).
    Program(&'a Path),
    /// Anything else: run through the system shell, so arguments work.
    Shell(&'a str),
}

/// Decides how to run `command`. `exists` reports whether a path exists (a
/// parameter so this can be tested without touching the file system).
pub fn classify<'a>(command: &'a str, exists: impl Fn(&Path) -> bool) -> Option<LaunchTarget<'a>> {
    let command = command.trim();
    if command.is_empty() {
        return None;
    }
    if has_url_scheme(command) {
        return Some(LaunchTarget::Open(command));
    }
    let unquoted = command
        .strip_prefix('"')
        .and_then(|c| c.strip_suffix('"'))
        .unwrap_or(command);
    let path = Path::new(unquoted);
    if exists(path) {
        let is_program = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"));
        return Some(if is_program {
            LaunchTarget::Program(path)
        } else {
            LaunchTarget::Open(unquoted)
        });
    }
    Some(LaunchTarget::Shell(command))
}

/// `scheme://...`, where the scheme is at least two characters (so that a
/// Windows drive letter like `C:/` isn't mistaken for one).
fn has_url_scheme(s: &str) -> bool {
    s.split_once("://").is_some_and(|(scheme, _)| {
        scheme.len() > 1
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    })
}

/// Starts `command` without waiting for it to finish.
pub fn launch(command: &str) -> io::Result<()> {
    match classify(command, Path::exists) {
        None => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "no launch command set",
        )),
        Some(LaunchTarget::Open(target)) => open::that_detached(target),
        Some(LaunchTarget::Program(path)) => {
            let mut cmd = Command::new(path);
            if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
                cmd.current_dir(dir);
            }
            cmd.spawn().map(drop)
        }
        Some(LaunchTarget::Shell(line)) => shell(line).spawn().map(drop),
    }
}

#[cfg(windows)]
fn shell(line: &str) -> Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut cmd = Command::new("cmd");
    // raw_arg: pass the line exactly as typed, quotes included.
    cmd.arg("/C").raw_arg(line).creation_flags(CREATE_NO_WINDOW);
    cmd
}

#[cfg(not(windows))]
fn shell(line: &str) -> Command {
    let mut cmd = Command::new("sh");
    cmd.arg("-c").arg(line);
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    fn classify_with<'a>(command: &'a str, existing: &[&str]) -> Option<LaunchTarget<'a>> {
        classify(command, |p| existing.iter().any(|e| Path::new(e) == p))
    }

    #[test]
    fn blank_commands_do_nothing() {
        assert_eq!(classify_with("   ", &[]), None);
    }

    #[test]
    fn urls_are_opened() {
        assert_eq!(
            classify_with(" steam://rungameid/620 ", &[]),
            Some(LaunchTarget::Open("steam://rungameid/620"))
        );
        assert_eq!(
            classify_with("com.epicgames.launcher://apps/x?action=launch", &[]),
            Some(LaunchTarget::Open(
                "com.epicgames.launcher://apps/x?action=launch"
            ))
        );
    }

    #[test]
    fn existing_programs_run_directly_even_when_quoted() {
        let exe = r"C:\Games\My Game\game.exe";
        assert_eq!(
            classify_with(r#""C:\Games\My Game\game.exe""#, &[exe]),
            Some(LaunchTarget::Program(Path::new(exe)))
        );
        assert_eq!(
            classify_with(
                r"C:\Games\My Game\GAME.EXE",
                &[r"C:\Games\My Game\GAME.EXE"]
            ),
            Some(LaunchTarget::Program(Path::new(
                r"C:\Games\My Game\GAME.EXE"
            )))
        );
    }

    #[test]
    fn other_existing_files_are_opened() {
        assert_eq!(
            classify_with(r"C:\Games\shortcut.lnk", &[r"C:\Games\shortcut.lnk"]),
            Some(LaunchTarget::Open(r"C:\Games\shortcut.lnk"))
        );
    }

    #[test]
    fn everything_else_goes_to_the_shell() {
        let cmd = r#""C:\Games\game.exe" -windowed"#;
        assert_eq!(
            classify_with(cmd, &[r"C:\Games\game.exe"]),
            Some(LaunchTarget::Shell(cmd))
        );
        // A drive letter is not a URL scheme.
        assert_eq!(
            classify_with("C://missing.exe", &[]),
            Some(LaunchTarget::Shell("C://missing.exe"))
        );
    }
}
