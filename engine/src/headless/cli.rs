//! The arguments of `disk-viewer-cli`, and what each command prints.

use std::fmt::Write as _;
use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use serde::Serialize;

use super::{mcp, query};
use crate::disks;
use crate::engine::Engine;

const USAGE: &str = "\
Usage:
  disk-viewer-cli disks      the disks and how full they are
  disk-viewer-cli folder <path> [--limit N] [--refresh]
                             what takes the space in a folder
  disk-viewer-cli mcp        an MCP server over stdio with the same two answers
  disk-viewer-cli --help

  --limit N   rows to list, 1 to 100 (default 20); the others are grouped
  --refresh   scan the disk again instead of using the saved scan

Output is JSON, with sizes in bytes and times in Unix milliseconds.";

#[derive(Debug, PartialEq)]
enum Command {
    Help,
    Disks,
    Folder {
        path: String,
        rows: usize,
        refresh: bool,
    },
    Mcp,
}

/// `folder "C:\" --refresh` arrives as the one argument `C:" --refresh`, because
/// the backslash escapes the quote. No path holds a quote, so split there.
fn split_at_quotes(args: Vec<String>) -> Vec<String> {
    let mut split = Vec::new();
    for arg in args {
        match arg.split_once('"') {
            Some((path, more)) if more.starts_with(' ') => {
                split.push(path.to_owned());
                split.extend(more.split_whitespace().map(str::to_owned));
            }
            _ => split.push(arg),
        }
    }
    split
}

fn parse(args: Vec<String>) -> Result<Command, String> {
    let args = split_at_quotes(args);
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        return Ok(Command::Help);
    }
    let mut args = args.into_iter();
    let command = args.next().ok_or("Which command?")?;
    let command = match command.as_str() {
        "disks" => Command::Disks,
        "mcp" => Command::Mcp,
        "folder" => {
            let (mut path, mut rows, mut refresh) = (None, query::DEFAULT_ROWS, false);
            while let Some(arg) = args.next() {
                match arg.as_str() {
                    "--refresh" => refresh = true,
                    "--limit" => {
                        rows = args
                            .next()
                            .and_then(|value| value.parse().ok())
                            .filter(|rows| (1..=query::MOST_ROWS).contains(rows))
                            .ok_or("--limit takes a number from 1 to 100.")?;
                    }
                    _ if arg.starts_with('-') => return Err(format!("Unknown option {arg}.")),
                    _ if path.is_some() => {
                        return Err("One path only. Quote a path that has spaces.".into());
                    }
                    _ => path = Some(arg),
                }
            }
            Command::Folder {
                path: path.ok_or("folder takes a path.")?,
                rows,
                refresh,
            }
        }
        _ => return Err(format!("Unknown command {command}.")),
    };
    match args.next() {
        Some(extra) => Err(format!("Unexpected argument {extra}.")),
        None => Ok(command),
    }
}

/// The same JSON in ASCII only, so that no code page can garble it in a pipe.
fn ascii(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            for unit in c.encode_utf16(&mut [0; 2]) {
                let _ = write!(out, "\\u{unit:04x}");
            }
        }
    }
    out
}

fn print(value: &impl Serialize) -> Result<(), String> {
    let mut json = serde_json::to_string(value).map_err(|e| e.to_string())?;
    let mut out = io::stdout().lock();
    if !out.is_terminal() {
        json = ascii(&json);
    }
    writeln!(out, "{json}").map_err(|e| e.to_string())
}

fn execute(command: Command) -> Result<(), String> {
    if command == Command::Help {
        println!("{USAGE}");
        return Ok(());
    }
    disks::suppress_error_dialogs();
    let dir = crate::data_dir().ok_or("LOCALAPPDATA is not set.")?;
    let engine = Arc::new(Engine::on_demand(dir, disks::list));
    match command {
        Command::Help => Ok(()),
        Command::Disks => print(&query::disks(&engine)),
        Command::Folder {
            path,
            rows,
            refresh,
        } => print(&query::folder(&engine, &path, rows, refresh, None)?),
        Command::Mcp => {
            let output = Arc::new(Mutex::new(io::stdout()));
            mcp::serve(engine, io::stdin().lock(), output).map_err(|e| e.to_string())
        }
    }
}

pub fn run() -> ExitCode {
    let args = std::env::args_os().skip(1);
    let args = args.map(|arg| arg.to_string_lossy().into_owned());
    let command = match parse(args.collect()) {
        Ok(command) => command,
        Err(message) => {
            eprintln!("{message}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match execute(command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(args: &[&str]) -> Result<Command, String> {
        parse(args.iter().map(|&arg| arg.to_owned()).collect())
    }

    fn folder(path: &str, rows: usize, refresh: bool) -> Result<Command, String> {
        Ok(Command::Folder {
            path: path.into(),
            rows,
            refresh,
        })
    }

    #[test]
    fn reads_the_three_commands() {
        assert_eq!(read(&["disks"]), Ok(Command::Disks));
        assert_eq!(read(&["mcp"]), Ok(Command::Mcp));
        assert_eq!(read(&["folder", "--help"]), Ok(Command::Help));
        assert_eq!(read(&["folder", r"C:\a b"]), folder(r"C:\a b", 20, false));
        assert_eq!(
            read(&["folder", "--refresh", "C:", "--limit", "5"]),
            folder("C:", 5, true)
        );
        // What `folder "C:\" --limit 5` turns into.
        assert_eq!(
            read(&["folder", r#"C:" --limit 5"#]),
            folder("C:", 5, false)
        );
    }

    #[test]
    fn rejects_wrong_usage() {
        for args in [
            &[][..],
            &["scan"],
            &["disks", "now"],
            &["mcp", "--port"],
            &["folder"],
            &["folder", "C:", "D:"],
            &["folder", "C:", "--depth"],
            &["folder", "C:", "--limit"],
            &["folder", "C:", "--limit", "0"],
            &["folder", "C:", "--limit", "101"],
            &["folder", "C:", "--limit", "five"],
        ] {
            assert!(read(args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn piped_output_is_ascii_and_means_the_same() {
        let value = serde_json::json!({"name": "été 🎉 \" \\"});
        let escaped = ascii(&value.to_string());
        assert!(escaped.is_ascii());
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&escaped).unwrap(),
            value
        );
    }
}
