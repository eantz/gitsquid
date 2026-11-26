//! Credential prompts for git and ssh.
//!
//! The app sets `GIT_ASKPASS` / `SSH_ASKPASS` to its own executable with
//! [`ASKPASS_ENV`] set. git/ssh then run us with the prompt text as the only
//! argument; we show a native system dialog and print the answer on stdout.
//! Nothing is stored by the app: git hands the answer to the user's own
//! credential helper (e.g. the macOS keychain), and ssh host keys are only
//! accepted when the user explicitly confirms the fingerprint ssh shows.

pub const ASKPASS_ENV: &str = "GITSQUID_ASKPASS";

pub fn is_askpass_invocation() -> bool {
    std::env::var_os(ASKPASS_ENV).is_some()
}

/// Entry point in askpass mode. Returns the process exit code.
pub fn run() -> i32 {
    let prompt = std::env::args().skip(1).collect::<Vec<_>>().join(" ");
    let lower = prompt.to_ascii_lowercase();
    let is_confirm = lower.contains("(yes/no") || lower.contains("are you sure you want to continue connecting");
    let is_secret = !is_confirm && (lower.contains("password") || lower.contains("passphrase") || lower.contains("token") || lower.contains("pin"));
    match ask(&prompt, is_secret, is_confirm) {
        Some(answer) => {
            println!("{answer}");
            0
        }
        None => 1,
    }
}

#[cfg(target_os = "macos")]
fn ask(prompt: &str, secret: bool, confirm: bool) -> Option<String> {
    use std::process::Command;
    // The prompt is passed as an argv item, never spliced into the script.
    let script: Vec<&str> = if confirm {
        vec![
            "on run argv",
            "set r to display dialog (item 1 of argv) with title \"GitSquid - verify SSH host\" buttons {\"Cancel\", \"Trust host\"} default button \"Cancel\" with icon caution",
            "if button returned of r is \"Trust host\" then return \"yes\"",
            "return \"no\"",
            "end run",
        ]
    } else if secret {
        vec![
            "on run argv",
            "return text returned of (display dialog (item 1 of argv) with title \"GitSquid - Git credentials\" default answer \"\" with hidden answer buttons {\"Cancel\", \"OK\"} default button \"OK\")",
            "end run",
        ]
    } else {
        vec![
            "on run argv",
            "return text returned of (display dialog (item 1 of argv) with title \"GitSquid - Git credentials\" default answer \"\" buttons {\"Cancel\", \"OK\"} default button \"OK\")",
            "end run",
        ]
    };
    let mut cmd = Command::new("/usr/bin/osascript");
    for line in &script {
        cmd.arg("-e").arg(line);
    }
    cmd.arg(prompt);
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim_end_matches(['\n', '\r']).to_string();
    if confirm && s != "yes" {
        return None;
    }
    Some(s)
}

#[cfg(not(target_os = "macos"))]
fn ask(prompt: &str, secret: bool, _confirm: bool) -> Option<String> {
    use std::process::Command;
    // Linux: zenity if available; otherwise fail and let git report it.
    let mut cmd = Command::new("zenity");
    if secret {
        cmd.args(["--password", "--title", "GitSquid - Git credentials"]);
    } else {
        cmd.args(["--entry", "--title", "GitSquid - Git credentials", "--text", prompt]);
    }
    let out = cmd.output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim_end().to_string())
}
