//! Open a URL in the user's browser with the platform opener.
//!
//! Only `http://` and `https://` URLs are opened: URLs come from PR bodies
//! that anyone can write, and an opener given a `file:` path or a custom
//! scheme would launch whatever the OS maps it to.

use std::process::{Command, Stdio};

/// Start the platform opener (`open` on macOS, `rundll32` on Windows,
/// `xdg-open` elsewhere) on `url`. Returns once the opener started; it runs
/// detached from the terminal and is reaped on a background thread.
pub(crate) fn open_in_browser(url: &str) -> Result<(), String> {
    if !is_web_url(url) {
        return Err(format!("not an http(s) URL: {url}"));
    }
    let (program, args) = opener(url);
    let mut child = Command::new(program)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("{program}: {e}"))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

fn is_web_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    (lower.starts_with("https://") || lower.starts_with("http://"))
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

#[cfg(target_os = "macos")]
fn opener(url: &str) -> (&'static str, Vec<String>) {
    ("open", vec![url.to_string()])
}

/// `rundll32` takes the URL as one argument; `cmd /C start` would let `&` in
/// a URL start a second command.
#[cfg(windows)]
fn opener(url: &str) -> (&'static str, Vec<String>) {
    (
        "rundll32",
        vec!["url.dll,FileProtocolHandler".to_string(), url.to_string()],
    )
}

#[cfg(all(not(target_os = "macos"), not(windows)))]
fn opener(url: &str) -> (&'static str, Vec<String>) {
    ("xdg-open", vec![url.to_string()])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_refuse_urls_that_are_not_http() {
        for url in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "ssh://host",
            "https://x/a b",
            "https://x/\nb",
        ] {
            assert!(open_in_browser(url).is_err(), "{url:?} must be refused");
        }
    }

    #[test]
    fn should_accept_http_and_https_urls() {
        assert!(is_web_url("https://github.com/user-attachments/assets/abc"));
        assert!(is_web_url("HTTP://example.com/a.png"));
    }
}
