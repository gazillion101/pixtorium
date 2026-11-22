//! The command line (docs/requirements/usability.md, UX-140): files to open,
//! `--agents`, `--driver PORT`, and `--help` / `--version` like any program.

use std::ffi::OsString;
use std::path::PathBuf;

pub const USAGE: &str = "Usage: pixtorium [OPTIONS] [FILE...]

Opens the pictures given, each in its own tab.

Options:
      --agents         let AI agents edit the open pictures (MCP on 127.0.0.1)
      --driver PORT    serve the GUI driver for automated testing (default 8738)
      --assistant-prompt [tiny]
                       print the short prompt and tools (PROMPT=short), or
                       the tiny one (PROMPT=tiny), as JSON, and exit
  -V, --version        print the version and exit
  -h, --help           print this help and exit";

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Run {
        files: Vec<PathBuf>,
        agents: bool,
        driver: Option<String>,
    },
    /// Print this and exit successfully.
    Print(String),
}

pub fn version() -> String {
    format!("Pixtorium {}", env!("CARGO_PKG_VERSION"))
}

/// Reads the arguments after the program's name. An unknown option is an
/// error (it is not a file name); `--` ends the options, so a file called
/// `--odd` can still be opened.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command, String> {
    let mut args = args.into_iter();
    let (mut files, mut agents, mut driver) = (Vec::new(), false, None);
    let mut only_files = false;
    while let Some(a) = args.next() {
        let text = a.to_string_lossy().into_owned();
        if only_files || !text.starts_with('-') || text == "-" {
            files.push(PathBuf::from(a));
            continue;
        }
        match text.as_str() {
            "--" => only_files = true,
            // Finder passes a process serial number to old-style launches.
            _ if text.starts_with("-psn_") => {}
            "--agents" => agents = true,
            "--driver" => {
                driver = Some(
                    args.next()
                        .and_then(|p| p.into_string().ok())
                        .unwrap_or_else(|| "8738".into()),
                )
            }
            "-h" | "--help" => return Ok(Command::Print(USAGE.into())),
            "-V" | "--version" => return Ok(Command::Print(version())),
            // AS-107: what a tuned model is sent, for its training data.
            "--assistant-prompt" => {
                // AS-125: `--assistant-prompt tiny` prints the tiny one.
                let tiny = args.next().is_some_and(|a| a == "tiny");
                return Ok(Command::Print(if tiny {
                    crate::assistant::short::dump_tiny()
                } else {
                    crate::assistant::short::dump()
                }));
            }
            _ => {
                return Err(format!("pixtorium: unknown option `{text}`\n\n{USAGE}"));
            }
        }
    }
    Ok(Command::Run {
        files,
        agents,
        driver,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Result<Command, String> {
        parse(args.iter().map(OsString::from))
    }

    #[test]
    fn files_and_options_are_read() {
        assert_eq!(
            p(&["a.png", "--agents", "b.jpg", "--driver", "9000"]),
            Ok(Command::Run {
                files: vec!["a.png".into(), "b.jpg".into()],
                agents: true,
                driver: Some("9000".into()),
            })
        );
        // The driver's port has a default.
        assert_eq!(
            p(&["--driver"]),
            Ok(Command::Run {
                files: vec![],
                agents: false,
                driver: Some("8738".into())
            })
        );
        assert_eq!(
            p(&[]),
            Ok(Command::Run {
                files: vec![],
                agents: false,
                driver: None
            })
        );
    }

    #[test]
    fn help_and_version_print_and_unknown_options_are_errors() {
        for flag in ["-h", "--help"] {
            assert_eq!(p(&["x.png", flag]), Ok(Command::Print(USAGE.into())));
        }
        match p(&["--assistant-prompt"]) {
            Ok(Command::Print(t)) => assert!(t.contains("\"system\"") && t.contains("\"apply\"")),
            other => panic!("{other:?}"),
        }
        // AS-125: the tiny prompt, without the operations' glossary.
        match (
            p(&["--assistant-prompt"]),
            p(&["--assistant-prompt", "tiny"]),
        ) {
            (Ok(Command::Print(short)), Ok(Command::Print(tiny))) => {
                assert!(short.contains("curves: ") && !tiny.contains("curves: "));
                assert!(tiny.contains("\"apply\"") && tiny.len() < short.len());
            }
            other => panic!("{other:?}"),
        }
        for flag in ["-V", "--version"] {
            let Ok(Command::Print(v)) = p(&[flag]) else {
                panic!("{flag}")
            };
            assert!(v.starts_with("Pixtorium 0."), "{v}");
        }
        assert!(matches!(p(&["-psn_0_12345"]), Ok(Command::Run { .. })));
        let e = p(&["--bogus"]).unwrap_err();
        assert!(
            e.contains("unknown option `--bogus`") && e.contains("Usage:"),
            "{e}"
        );
        // A file whose name starts with a dash, after `--`.
        assert_eq!(
            p(&["--", "--odd.png", "-h"]),
            Ok(Command::Run {
                files: vec!["--odd.png".into(), "-h".into()],
                agents: false,
                driver: None
            })
        );
    }
}
