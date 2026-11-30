use std::io::Write;
use std::process::{Command, Stdio};

use crate::error::Error;

pub fn open_url(url: &str) -> Result<(), Error> {
    let (program, args) = open_command(url);
    let status = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|err| {
            Error::unavailable(format!(
                "Could not run `{program}` to open the short URL: {err}"
            ))
        })?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::unavailable(format!(
            "`{program}` exited with {status} while opening the short URL."
        )))
    }
}

#[derive(Debug)]
pub struct CopyDelivery {
    pub copied: bool,
    pub sequence: Option<String>,
}

enum ClipboardError {
    Missing,
    Failed(Error),
}

/// OSC 52 clipboard copy. `tmux` wraps the sequence so it passes through tmux.
pub fn osc52(text: &str, tmux: bool) -> String {
    let encoded = base64_encode(text.as_bytes());
    let osc = format!("\u{1b}]52;c;{encoded}\u{7}");
    if tmux {
        format!(
            "\u{1b}Ptmux;{}\u{1b}\\",
            osc.replace('\u{1b}', "\u{1b}\u{1b}")
        )
    } else {
        osc
    }
}

pub fn deliver_copy(
    text: &str,
    stdout_is_terminal: bool,
    tmux: bool,
) -> Result<CopyDelivery, Error> {
    let sequence = stdout_is_terminal.then(|| osc52(text, tmux));
    finish_copy(copy_to_clipboard(text), sequence)
}

fn finish_copy(
    attempt: Result<(), ClipboardError>,
    sequence: Option<String>,
) -> Result<CopyDelivery, Error> {
    match attempt {
        Ok(()) => Ok(CopyDelivery {
            copied: true,
            sequence,
        }),
        Err(ClipboardError::Missing) if sequence.is_some() => Ok(CopyDelivery {
            copied: false,
            sequence,
        }),
        Err(ClipboardError::Missing) => Err(missing_clipboard()),
        Err(ClipboardError::Failed(err)) => Err(err),
    }
}

fn copy_to_clipboard(text: &str) -> Result<(), ClipboardError> {
    if cfg!(target_os = "macos") {
        return map_pipe("pbcopy", &[], text);
    }
    if cfg!(target_os = "windows") {
        return map_pipe("clip", &[], text);
    }
    match map_pipe("wl-copy", &[], text) {
        Err(ClipboardError::Missing) => match map_pipe("xclip", &["-selection", "clipboard"], text)
        {
            Err(ClipboardError::Missing) => Err(ClipboardError::Missing),
            other => other,
        },
        other => other,
    }
}

fn map_pipe(program: &str, args: &[&str], text: &str) -> Result<(), ClipboardError> {
    match pipe_to(program, args, text) {
        Ok(()) => Ok(()),
        Err(err) if missing_program(&err.message) => Err(ClipboardError::Missing),
        Err(err) => Err(ClipboardError::Failed(err)),
    }
}

fn missing_clipboard() -> Error {
    if cfg!(target_os = "macos") {
        Error::unavailable(
            "Clipboard is unavailable. `pbcopy` was not found. Use `--json` and read `link.shortURL`.",
        )
    } else if cfg!(target_os = "windows") {
        Error::unavailable(
            "Clipboard is unavailable. `clip` was not found. Use `--json` and read `link.shortURL`.",
        )
    } else {
        Error::unavailable(
            "Clipboard is unavailable. Install `wl-copy` or `xclip`, or use `--json` and read `link.shortURL`.",
        )
    }
}

fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut index = 0;
    while index + 3 <= bytes.len() {
        let value = (u32::from(bytes[index]) << 16)
            | (u32::from(bytes[index + 1]) << 8)
            | u32::from(bytes[index + 2]);
        push_base64(&mut out, value, 4);
        index += 3;
    }
    match bytes.len() - index {
        1 => {
            let value = u32::from(bytes[index]) << 16;
            push_base64(&mut out, value, 2);
            out.push('=');
            out.push('=');
        }
        2 => {
            let value = (u32::from(bytes[index]) << 16) | (u32::from(bytes[index + 1]) << 8);
            push_base64(&mut out, value, 3);
            out.push('=');
        }
        _ => {}
    }
    out
}

fn push_base64(out: &mut String, value: u32, chars: usize) {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let shifts = [18, 12, 6, 0];
    for shift in shifts.into_iter().take(chars) {
        out.push(TABLE[((value >> shift) & 0x3f) as usize] as char);
    }
}

fn open_command(url: &str) -> (&'static str, Vec<&str>) {
    if cfg!(target_os = "macos") {
        ("open", vec![url])
    } else if cfg!(target_os = "windows") {
        ("cmd", vec!["/C", "start", "", url])
    } else {
        ("xdg-open", vec![url])
    }
}

fn pipe_to(program: &str, args: &[&str], text: &str) -> Result<(), Error> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                Error::unavailable(format!("Program `{program}` was not found."))
            } else {
                Error::unavailable(format!("Could not run `{program}`: {err}"))
            }
        })?;
    {
        let stdin = child
            .stdin
            .as_mut()
            .ok_or_else(|| Error::unavailable(format!("Could not write to `{program}` stdin.")))?;
        stdin.write_all(text.as_bytes()).map_err(Error::io)?;
    }
    let status = child.wait().map_err(Error::io)?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::unavailable(format!(
            "`{program}` exited with {status}."
        )))
    }
}

fn missing_program(message: &str) -> bool {
    message.contains("was not found")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opener_matches_the_platform() {
        let (program, _) = open_command("https://willc.pro/docs");
        if cfg!(target_os = "macos") {
            assert_eq!(program, "open");
        } else if cfg!(target_os = "windows") {
            assert_eq!(program, "cmd");
        } else {
            assert_eq!(program, "xdg-open");
        }
    }

    #[test]
    fn osc52_copies_the_short_url_and_wraps_tmux() {
        let text = "https://willc.pro/docs";
        let sequence = osc52(text, false);
        assert_eq!(
            sequence,
            "\u{1b}]52;c;aHR0cHM6Ly93aWxsYy5wcm8vZG9jcw==\u{7}"
        );
        assert_eq!(
            osc52(text, true),
            "\u{1b}Ptmux;\u{1b}\u{1b}]52;c;aHR0cHM6Ly93aWxsYy5wcm8vZG9jcw==\u{7}\u{1b}\\"
        );
    }

    #[test]
    fn missing_clipboard_on_a_terminal_still_returns_osc52() {
        let sequence = osc52("https://willc.pro/docs", false);
        let delivered = finish_copy(Err(ClipboardError::Missing), Some(sequence.clone())).unwrap();
        assert!(!delivered.copied);
        assert_eq!(delivered.sequence.as_deref(), Some(sequence.as_str()));

        let missing = finish_copy(Err(ClipboardError::Missing), None).unwrap_err();
        assert_eq!(missing.code, "unavailable");
        assert!(missing.message.contains("link.shortURL"));

        let failed = finish_copy(
            Err(ClipboardError::Failed(Error::unavailable("wl-copy failed"))),
            Some(sequence),
        )
        .unwrap_err();
        assert_eq!(failed.message, "wl-copy failed");

        let copied = finish_copy(Ok(()), None).unwrap();
        assert!(copied.copied);
        assert!(copied.sequence.is_none());
    }
}
