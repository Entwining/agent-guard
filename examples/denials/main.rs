//! Measures past guard denials from the local `sessidx` index; see the denial measurement section of `docs/development.md`.

#![cfg_attr(not(test), deny(clippy::unwrap_used))]

mod export;
mod outcome;
mod report;
mod shape;
mod worksheet;

use std::{
    io::{self, BufRead, Write},
    os::unix::fs::OpenOptionsExt,
    process::ExitCode,
};

const USAGE: &str = "usage: denials export --since DATE --until DATE --out EXPORT\n       denials report --ledger LEDGER [--worksheet WORKSHEET] < EXPORT";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["export", "--since", since, "--until", until, "--out", path] => export::run(since, until)
            .and_then(|rows| {
                let text: String = rows.iter().map(|row| format!("{row}\n")).collect();
                private(path, &text)?;
                println!("{} denial records", rows.len());
                Ok(())
            }),
        ["report", "--ledger", ledger, rest @ ..] => {
            let worksheet = match rest {
                [] => None,
                ["--worksheet", path] => Some(*path),
                _ => return usage(),
            };
            read_rows().and_then(|rows| {
                let home = std::env::var("HOME").map_err(|_| "HOME is not set".to_owned())?;
                let report = report::run(&rows, ledger, &home)?;
                if let Some(path) = worksheet {
                    private(path, &report.worksheet)?;
                }
                io::stdout()
                    .lock()
                    .write_all(report.measurement.as_bytes())
                    .map_err(|e| e.to_string())
            })
        }
        _ => return usage(),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::FAILURE
}

/// Writes session text to a new file only its owner can read, refusing to
/// replace an existing one.
fn private(path: &str, text: &str) -> Result<(), String> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .map_err(|e| format!("{path}: {e}"))
}

fn read_rows() -> Result<Vec<serde_json::Value>, String> {
    io::stdin()
        .lock()
        .lines()
        .filter(|line| line.as_ref().map_or(true, |line| !line.trim().is_empty()))
        .map(|line| {
            let line = line.map_err(|e| e.to_string())?;
            serde_json::from_str(&line).map_err(|e| format!("export row: {e}"))
        })
        .collect()
}
