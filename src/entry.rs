//! The executable boundary: the hook entry and the checker it runs in process.

use crate::{
    Context, Event,
    adapters::{self, Consumer},
    filesystem::{DiskProbe, Probe},
};
use std::{
    cell::Cell,
    io::{self, Read, Write},
    os::unix::ffi::OsStrExt,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

mod decision;
use decision::Decision;

pub const CHECKER_TIMEOUT: Duration = Duration::from_millis(2500);
/// The whole call, from entry to verdict, well inside every consumer's hook timeout.
pub const ENTRY_TIMEOUT: Duration = Duration::from_millis(2800);

fn options(args: &[String]) -> Option<(Consumer, String, bool)> {
    let mut runtime = "";
    let mut cwd = "";
    let mut claude_sandbox_git = false;
    let mut index = 0;
    while index < args.len() {
        if args[index] == "--claude-sandbox-git" {
            claude_sandbox_git = true;
            index += 1;
            continue;
        }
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
        "agy" => Consumer::Agy,
        _ => return None,
    };
    (!cwd.is_empty() && (!claude_sandbox_git || consumer == Consumer::Claude))
        .then(|| (consumer, cwd.to_owned(), claude_sandbox_git))
}

pub fn check(
    args: &[String],
    input: &mut dyn Read,
    output: &mut dyn Write,
    error: &mut dyn Write,
) -> i32 {
    check_event(args, input, output, error, None)
}

fn check_event(
    args: &[String],
    input: &mut dyn Read,
    output: &mut dyn Write,
    error: &mut dyn Write,
    mut decision: Option<&mut Decision>,
) -> i32 {
    let deadline = Instant::now() + CHECKER_TIMEOUT;
    let Some((consumer, cwd, claude_sandbox_git)) = options(args) else {
        // A misregistered hook blocks every call with this text as its reason.
        let _ = writeln!(
            error,
            "[error:agent-guard/usage] The hook command is not a supported agent-guard invocation, so this call is blocked. Ask the checker owner to call `agent-guard --runtime claude|codex|pi|agy` as described in docs/setup.md, then recheck the call."
        );
        return 2;
    };
    if let Some(record) = decision.as_mut() {
        record.runtime = Some(consumer);
    }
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
                workflow_rules: declaration.rules,
                claude_sandbox_git,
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
        if let Some(decision) = decision {
            decision.observe(&result);
        }
        let wire = adapters::render(consumer, &result);
        output.write_all(wire.stdout.as_bytes())?;
        error.write_all(wire.stderr.as_bytes())?;
        // A rendered check failure exits like a denial so the entry
        // publishes its reason; only an unrendered fault exits 1 and is dropped.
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

pub struct Declaration {
    pub rules: Vec<crate::workflow::Rule>,
    /// The declared directories as absolute paths.
    pub dirs: Vec<String>,
    /// Both files, their directory and where links lead them.
    pub paths: Vec<String>,
}

fn optional(file: &str) -> io::Result<Option<Vec<u8>>> {
    match std::fs::read(file) {
        Ok(bytes) => Ok(Some(bytes)),
        // A link whose target is missing still declares something unreadable.
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) && matches!(DiskProbe.read_link(Path::new(file)), Ok(None)) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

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
    let workflows = format!("{dir}/rules.json");
    // Agents may not create the declaration either, and a dotfiles manager
    // can link its directory or file elsewhere, where a change reaches it too.
    let mut paths = vec![dir.clone(), file.clone(), workflows.clone()];
    for path in [&dir, &file, &workflows] {
        if let Some(path) = canonical(Path::new(path))
            && !paths.contains(&path)
        {
            paths.push(path);
        }
    }
    let rules_fault = crate::CheckError {
        kind: crate::CheckErrorKind::RulesFault,
    };
    let rules = match optional(&workflows).map_err(|_| rules_fault)? {
        None => Vec::new(),
        Some(bytes) => crate::workflow::parse(&bytes).ok_or(rules_fault)?,
    };
    let Some(bytes) = optional(&file).map_err(|_| fault)? else {
        return Ok(Declaration {
            dirs: Vec::new(),
            paths,
            rules,
        });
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
    Ok(Declaration { dirs, paths, rules })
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

fn fault(error: &mut dyn Write, marker: &str, cause: &str) -> i32 {
    let _ = writeln!(
        error,
        "[error:agent-guard/{marker}] The agent guard could not complete its check ({cause}), so this call is blocked. Split the work into smaller calls naming explicit public targets and recheck each call; if a call naming a single target is still blocked, report that target and this message to the user and continue with work that does not need it. If a call that reads a single public file is blocked too, run agent-guard --version and report this message to the user, with the version if that command ran."
    );
    2
}

/// Checks the event into buffers, so a check that panics or misses the entry
/// deadline publishes nothing it produced. The directory the consumer started
/// the hook in stands in for an event that names none.
fn evaluate(
    args: &[String],
    input: &mut dyn Read,
    decision: Option<&mut Decision>,
) -> (i32, Vec<u8>, Vec<u8>) {
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let cwd = std::env::current_dir()
        .ok()
        .and_then(|cwd| cwd.into_os_string().into_string().ok());
    let status = cwd.map_or(1, |cwd| {
        let mut args = args.to_vec();
        args.extend(["--cwd".to_owned(), cwd]);
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            check_event(&args, input, &mut stdout, &mut stderr, decision)
        }))
        .unwrap_or(1)
    });
    (status, stdout, stderr)
}

fn publish(status: i32, stdout: &[u8], stderr: &[u8]) -> i32 {
    match status {
        0 => {
            let _ = io::stdout().write_all(stdout);
            0
        }
        2 if !stderr.is_empty() => {
            let _ = io::stderr().write_all(stderr);
            2
        }
        2 => fault(&mut io::stderr(), "reason_missing", "guard gave no reason"),
        _ => fault(&mut io::stderr(), "checker_incomplete", "guard failed"),
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "The entry deadline ends the call while the check may still be running, and returning from main would wait for it."
)]
fn expire() -> ! {
    fault(&mut io::stderr(), "checker_incomplete", "guard failed");
    std::process::exit(2)
}

/// Runs one hook call. The verdict and the entry deadline race to claim the
/// call, and only the winner writes; a crash that ends the process without
/// either is left to the consumer's failure policy.
pub fn run(args: &[String], input: &mut dyn Read) -> i32 {
    let started = Instant::now();
    if !std::env::var_os("HOME").is_some_and(|home| home.as_bytes().starts_with(b"/")) {
        return fault(
            &mut io::stderr(),
            "relative_home",
            "HOME is not an absolute path",
        );
    }
    static CLAIMED: AtomicBool = AtomicBool::new(false);
    let watchdog = std::thread::Builder::new().spawn(move || {
        std::thread::sleep(ENTRY_TIMEOUT.saturating_sub(started.elapsed()));
        if !CLAIMED.swap(true, Ordering::AcqRel) {
            expire();
        }
    });
    if watchdog.is_err() {
        return fault(&mut io::stderr(), "checker_incomplete", "guard failed");
    }
    // A caught panic becomes a fault; its default report would lead stderr.
    std::panic::set_hook(Box::new(|_| {}));
    let mut decision = args
        .first()
        .is_some_and(|arg| arg == "--record")
        .then(Decision::default);
    let args = if decision.is_some() { &args[1..] } else { args };
    let (status, stdout, stderr) = evaluate(args, input, decision.as_mut());
    if CLAIMED.swap(true, Ordering::AcqRel) {
        // The deadline has written its fault and is ending the process.
        loop {
            std::thread::park();
        }
    }
    if let Some(decision) = decision {
        decision.publish(status, started);
    }
    publish(status, &stdout, &stderr)
}

pub fn main(args: &[String]) -> i32 {
    match args.first().map(String::as_str) {
        Some("--check-rules") if args.len() == 1 => {
            let mut bytes = Vec::new();
            if io::stdin().read_to_end(&mut bytes).is_ok()
                && crate::workflow::parse(&bytes).is_some()
            {
                0
            } else {
                let _ = writeln!(io::stderr(), "Invalid workflow rules. See docs/setup.md.");
                2
            }
        }
        Some("--version") if args.len() == 1 => {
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
        // The checker alone, for development tools and tests that pass `--cwd`.
        Some("--checker") => check(
            &args[1..],
            &mut io::stdin(),
            &mut io::stdout(),
            &mut io::stderr(),
        ),
        _ => run(args, &mut io::stdin()),
    }
}
