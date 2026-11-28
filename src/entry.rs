//! Runner and checker boundaries for the native guard behind the shell entry.

use crate::{
    Context, Event,
    adapters::{self, Consumer},
    filesystem::{DiskProbe, Probe},
};
use std::{
    cell::Cell,
    io::{self, Read, Write},
    os::fd::AsFd,
    os::unix::process::ExitStatusExt,
    path::Path,
    process::{Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};

pub const CHECKER_TIMEOUT: Duration = Duration::from_millis(2500);
pub const SUPERVISOR_TIMEOUT: Duration = Duration::from_millis(2800);
pub const ENTRY_TIMEOUT: Duration = Duration::from_secs(3);

const USAGE: &str = "usage: agent-guard --runtime claude|codex|pi < event.json\n";

fn options(args: &[String]) -> Option<(Consumer, String)> {
    let mut runtime = "";
    let mut cwd = "";
    let mut index = 0;
    while index < args.len() {
        let (key, value) = if let Some(pair) = args[index].split_once('=') {
            pair
        } else {
            let key = args[index].as_str();
            index += 1;
            let value = args.get(index)?.as_str();
            if value != "-" && value.starts_with('-') {
                return None;
            }
            (key, value)
        };
        match key {
            "--runtime" => runtime = value,
            "--cwd" => cwd = value,
            _ => return None,
        }
        index += 1;
    }
    let consumer = match runtime {
        "claude" => Consumer::Claude,
        "codex" => Consumer::Codex,
        "pi" => Consumer::Pi,
        _ => return None,
    };
    (!cwd.is_empty()).then(|| (consumer, cwd.to_owned()))
}

pub fn check(
    args: &[String],
    input: &mut dyn Read,
    output: &mut dyn Write,
    error: &mut dyn Write,
) -> i32 {
    let deadline = Instant::now() + CHECKER_TIMEOUT;
    let Some((consumer, cwd)) = options(args) else {
        // A misregistered hook blocks every call with this text as its reason.
        let _ = writeln!(
            error,
            "[error:agent-guard/usage] The hook command is not a supported agent-guard invocation, so this call is blocked. Ask the checker owner to register the hook as `agent-guard --runtime claude|codex|pi`, then recheck the call."
        );
        return 2;
    };
    let mut bytes = Vec::new();
    let result = (|| -> io::Result<_> {
        input.read_to_end(&mut bytes)?;
        let home =
            crate::filesystem::canonicalize_home(std::env::var_os("HOME").unwrap_or_default())?;
        let home = home
            .to_str()
            .ok_or_else(|| io::Error::other("HOME is not UTF-8"))?;
        // The command inherits the hook's environment, so these name where
        // its clients keep credentials; a relative value names nothing fixed.
        let config_dirs: Vec<_> = crate::record::ConfigVariable::ALL
            .into_iter()
            .filter_map(|variable| {
                let value = std::env::var(variable.name()).ok()?;
                value.starts_with('/').then(|| crate::record::ConfigDir {
                    variable,
                    path: crate::filesystem::normalize(&value, "/", home),
                })
            })
            .collect();
        let result = declaration(&config_dirs, home).and_then(|declaration| {
            let context = Context {
                consumer,
                home: home.to_owned(),
                user: std::env::var("USER").ok(),
                config_dirs,
                credential_dirs: declaration.dirs,
                declaration_paths: declaration.paths,
                cwd,
                zsh_executor: consumer != Consumer::Pi,
                shell_observation_entries: Cell::new(0),
            };
            crate::policy::evaluate_native(
                Event {
                    bytes: &bytes,
                    context: &context,
                    probe: &mut DiskProbe,
                },
                deadline,
            )
        });
        let wire = adapters::render(consumer, &result);
        output.write_all(wire.stdout.as_bytes())?;
        error.write_all(wire.stderr.as_bytes())?;
        // A rendered check failure exits like a denial so the shell entry
        // forwards its reason; only an unrendered fault exits 1 and is dropped.
        Ok(wire.exit)
    })();
    match result {
        Ok(status) => status,
        Err(fault) => {
            let _ = writeln!(error, "{fault}");
            1
        }
    }
}

/// The consumer's credential directory declaration.
pub struct Declaration {
    /// The declared directories as absolute paths.
    pub dirs: Vec<String>,
    /// The paths whose change would change the declaration: its directory
    /// and file, and where links lead them.
    pub paths: Vec<String>,
}

/// Reads `credential-directories.json` from agent-guard's directory in the
/// XDG configuration home the hook's environment names, or in `~/.config`.
/// A declaration that cannot be read as a JSON array of directories starting
/// with `~/` or `/` faults, so a damaged file never silently drops the
/// protection it declares.
pub fn declaration(
    config_dirs: &[crate::record::ConfigDir],
    home: &str,
) -> Result<Declaration, crate::CheckError> {
    let fault = crate::CheckError {
        kind: crate::CheckErrorKind::DeclarationFault,
    };
    let config_home = config_dirs
        .iter()
        .find(|dir| dir.variable == crate::record::ConfigVariable::XdgConfigHome)
        .map_or_else(|| format!("{home}/.config"), |dir| dir.path.clone());
    let dir = format!("{}/agent-guard", config_home.trim_end_matches('/'));
    let file = format!("{dir}/credential-directories.json");
    // Agents may not create the declaration either, and a dotfiles manager
    // can link its directory or file elsewhere, where a change reaches it too.
    let mut paths = vec![dir.clone(), file.clone()];
    for path in [&dir, &file] {
        if let Some(path) = canonical(Path::new(path))
            && !paths.contains(&path)
        {
            paths.push(path);
        }
    }
    let bytes = match std::fs::read(&file) {
        Ok(bytes) => bytes,
        // A link whose target is missing still declares something unreadable.
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) && matches!(DiskProbe.read_link(Path::new(&file)), Ok(None)) =>
        {
            return Ok(Declaration {
                dirs: Vec::new(),
                paths,
            });
        }
        Err(_) => return Err(fault),
    };
    let declared: Vec<String> = serde_json::from_slice(&bytes).map_err(|_| fault)?;
    let dirs = declared
        .iter()
        .map(|dir| {
            // No path contains NUL.
            let dir = ((dir.starts_with("~/") || dir.starts_with('/')) && !dir.contains('\0'))
                .then(|| crate::filesystem::normalize(dir, "/", home))
                .ok_or(fault)?;
            // HOME and the directories above it hold the user's other files,
            // so they cannot be credential directories.
            (!crate::filesystem::within(home, &dir))
                .then_some(dir)
                .ok_or(fault)
        })
        .collect::<Result<_, _>>()?;
    Ok(Declaration { dirs, paths })
}

/// Where links lead `path`, or, while it does not exist, the name it would
/// have below where links lead its nearest existing parent.
fn canonical(path: &Path) -> Option<String> {
    let mut missing = Vec::new();
    let mut existing = path;
    loop {
        if let Ok(mut resolved) = crate::filesystem::canonicalize_declaration(existing) {
            resolved.extend(missing.iter().rev());
            return resolved.into_os_string().into_string().ok();
        }
        missing.push(existing.file_name()?);
        existing = existing.parent()?;
    }
}

pub fn checker_status(status: i32) -> i32 {
    if status == 2 { 3 } else { status }
}

pub fn status_code(status: ExitStatus) -> i32 {
    status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(1))
}

pub fn supervise(command: &mut Command) -> io::Result<i32> {
    let deadline = Instant::now() + SUPERVISOR_TIMEOUT;
    let mut child = command.spawn()?;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status_code(status)),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(2)),
            result => {
                // Even a polling or kill error must finish ownership of the child.
                let killed = child.kill();
                let waited = child.wait();
                result?;
                killed?;
                return waited.map(status_code);
            }
        }
    }
}

pub fn run(args: &[String]) -> io::Result<i32> {
    let mut child = Command::new(std::env::current_exe()?);
    // Sharing the stdout destination avoids an intermediary pipe that could
    // stall while the parent waits for the checker.
    let stdout = io::stdout().as_fd().try_clone_to_owned()?;
    child
        .arg("--supervised-checker")
        .args(args)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::from(stdout));
    supervise(&mut child)
}

pub fn lead_process_group() -> io::Result<()> {
    // The shell entry kills -$pid once this runner exits. Leading the group before
    // reading stdin or starting a child means a runner that began work always
    // owns that group, and every descendant inherits it.
    nix::unistd::setpgid(nix::unistd::Pid::from_raw(0), nix::unistd::Pid::from_raw(0))?;
    std::thread::Builder::new().spawn(|| {
        std::thread::sleep(ENTRY_TIMEOUT);
        // The group includes this runner, so a delivered kill also ends this call.
        if nix::sys::signal::killpg(nix::unistd::getpgrp(), nix::sys::signal::Signal::SIGKILL)
            .is_err()
        {
            std::process::abort();
        }
    })?;
    Ok(())
}

pub fn run_group(args: &[String]) -> io::Result<i32> {
    lead_process_group()?;
    run(args)
}

#[expect(
    clippy::print_stderr,
    reason = "The executable boundary reports usage and runner faults, which the shell entry blocks as guard failures."
)]
pub fn main(args: &[String]) -> i32 {
    match args.first().map(String::as_str) {
        Some("--version") => {
            if args.len() != 1 {
                eprint!("{USAGE}");
                return 2;
            }
            if writeln!(
                io::stdout(),
                "agent-guard {}",
                include_str!("../VERSION").trim()
            )
            .is_err()
            {
                return 1;
            }
            0
        }
        Some("--checker" | "--supervised-checker") => {
            let status = check(
                &args[1..],
                &mut io::stdin(),
                &mut io::stdout(),
                &mut io::stderr(),
            );
            if args[0] == "--supervised-checker" {
                checker_status(status)
            } else {
                status
            }
        }
        _ => match run_group(args) {
            Ok(status) => status,
            Err(error) => {
                eprintln!("{error}");
                1
            }
        },
    }
}
