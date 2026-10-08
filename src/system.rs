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

pub fn copy_text(text: &str) -> Result<(), Error> {
    if cfg!(target_os = "macos") {
        return pipe_to("pbcopy", &[], text);
    }
    if cfg!(target_os = "windows") {
        return pipe_to("clip", &[], text);
    }
    match pipe_to("wl-copy", &[], text) {
        Ok(()) => Ok(()),
        Err(err) if err.code == "unavailable" && missing_program(&err.message) => {
            pipe_to("xclip", &["-selection", "clipboard"], text).map_err(|_| {
                Error::unavailable(
                    "Clipboard is unavailable. Install `wl-copy` or `xclip`, or use `--json` and read `link.shortURL`.",
                )
            })
        }
        Err(err) => Err(err),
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
}
