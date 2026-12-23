use std::io::Write;
use std::process::{Command, Stdio};

/// Zero-dependency cross-platform OS clipboard wrapper.
/// Silently falls back to the editor's internal register when unavailable (or in tests).
#[derive(Debug, Clone, Copy)]
pub struct OsClipboard {
    enabled: bool,
}

impl Default for OsClipboard {
    fn default() -> Self {
        Self {
            enabled: !cfg!(test),
        }
    }
}

impl OsClipboard {
    pub fn set(&self, text: &str) -> bool {
        if !self.enabled || text.is_empty() {
            return false;
        }
        #[cfg(target_os = "macos")]
        {
            write_cmd("pbcopy", &[], text)
        }
        #[cfg(target_os = "linux")]
        {
            write_cmd("wl-copy", &[], text)
                || write_cmd("xclip", &["-selection", "clipboard"], text)
                || write_cmd("xsel", &["--clipboard", "--input"], text)
        }
        #[cfg(target_os = "windows")]
        {
            write_cmd("clip", &[], text)
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
        {
            false
        }
    }

    pub fn get(&self) -> Option<String> {
        if !self.enabled {
            return None;
        }
        #[cfg(target_os = "macos")]
        {
            read_cmd("pbpaste", &[])
        }
        #[cfg(target_os = "linux")]
        {
            read_cmd("wl-paste", &["--no-newline"])
                .or_else(|| read_cmd("xclip", &["-selection", "clipboard", "-o"]))
                .or_else(|| read_cmd("xsel", &["--clipboard", "--output"]))
        }
        #[cfg(target_os = "windows")]
        {
            read_cmd("powershell", &["-NoProfile", "-Command", "Get-Clipboard"])
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
        {
            None
        }
    }
}

#[allow(dead_code)]
fn write_cmd(program: &str, args: &[&str], text: &str) -> bool {
    let Ok(mut child) = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take()
        && stdin.write_all(text.as_bytes()).is_err()
    {
        return false;
    }
    child.wait().is_ok_and(|status| status.success())
}

#[allow(dead_code)]
fn read_cmd(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_in_unit_tests_by_default() {
        let clip = OsClipboard::default();
        assert!(!clip.set("should not touch host clipboard"));
        assert!(clip.get().is_none());
    }
}
