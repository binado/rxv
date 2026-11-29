//! Opening pages in a web browser.

use std::process::Command;

/// The command that opens `url`: `$BROWSER` if set, or the platform's default (`open`,
/// `xdg-open` or `start`). The caller decides how to run it.
pub fn browser_command(url: &str) -> Command {
    let mut command = match std::env::var("BROWSER").ok().filter(|b| !b.is_empty()) {
        Some(browser) => Command::new(browser),
        None if cfg!(target_os = "macos") => Command::new("open"),
        None if cfg!(windows) => {
            let mut command = Command::new("cmd");
            command.args(["/C", "start", ""]);
            command
        }
        None => Command::new("xdg-open"),
    };
    command.arg(url);
    command
}
