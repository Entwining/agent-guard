use super::{Result, process::*};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::os::unix::fs::OpenOptionsExt;
use std::{
    env,
    fs::{self, OpenOptions},
    io,
    path::{Path, PathBuf},
    time::Duration,
};

pub const FAULTS: &[&str] = &[
    "pipe",
    "large-reason",
    "slow-reason",
    "no-reason",
    "checker-failure",
    "panic",
    "partial-panic",
    "dependency-failure",
];
pub const CONTROLS: &[(&str, &str)] = &[
    ("failclosed", "checker-failure"),
    ("panic-report", "panic"),
    ("deadline", "slow-reason"),
    ("dependency", "dependency-failure"),
];
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProcessRecord {
    pub pid: i32,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LifecycleResult {
    #[serde(flatten)]
    pub process: ProcessResult,
    pub processes: Vec<ProcessRecord>,
    pub producer_bytes: usize,
}
#[derive(Debug)]
pub struct LifecycleFailure {
    pub result: LifecycleResult,
    pub cause: super::Error,
}
impl std::fmt::Display for LifecycleFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.cause.fmt(f)
    }
}
impl std::error::Error for LifecycleFailure {}
pub struct FaultPatch {
    pub entry: String,
    pub links: String,
    pub fixture: String,
}
fn replace(text: &str, old: &str, next: &str) -> Result<String> {
    if text.matches(old).count() != 1 {
        return Err(format!("fault injection marker count differs: {old:?}").into());
    }
    Ok(text.replacen(old, next, 1))
}
pub fn inject_fault(original: &str, links: &str, fault: &str, control: &str) -> Result<FaultPatch> {
    let mut links = links.to_owned();
    let mut entry = replace(
        original,
        "use crate::{",
        "mod lifecycle_fixture;\n\nuse crate::{",
    )?;
    entry = replace(
        &entry,
        "    let deadline = Instant::now() + CHECKER_TIMEOUT;",
        "    if let Some(status) = lifecycle_fixture::check(input, output, error) {\n        return status;\n    }\n    let deadline = Instant::now() + CHECKER_TIMEOUT;",
    )?;
    if fault == "dependency-failure" {
        links = replace(
            &links,
            "std::fs::read_to_string(\"/usr/share/firmlinks\")",
            if control == "dependency" {
                "Ok(String::new())"
            } else {
                "Err(std::io::Error::other(\"synthetic initialization failure\"))"
            },
        )?;
    }
    match control {
        "failclosed" => {
            entry = replace(
                &entry,
                "        _ => fault(&mut io::stderr(), \"checker_incomplete\", \"guard failed\"),",
                "        _ => 0,",
            )?
        }
        "panic-report" => {
            entry = replace(&entry, "    std::panic::set_hook(Box::new(|_| {}));", "")?
        }
        "deadline" => {
            entry = replace(
                &entry,
                "Duration::from_millis(2800)",
                "Duration::from_millis(6000)",
            )?
        }
        _ => {}
    }
    let fixture = replace(
        include_str!("testdata/fault.rs.txt"),
        "FAULT_LITERAL",
        &serde_json::to_string(fault)?,
    )?;
    Ok(FaultPatch {
        entry,
        links,
        fixture,
    })
}
pub fn violations(fault: &str, result: &LifecycleResult) -> Vec<String> {
    let mut problems = Vec::new();
    let process = &result.process;
    if process.timed_out || !process.spawn_error.is_empty() || !process.wait_error.is_empty() {
        problems.push("harness process did not complete normally".into());
    }
    if !(result.processes.len() == 1 && result.processes[0].pid == process.pid) {
        problems.push("the check did not run once inside the entry process".into());
    }
    match fault {
        "pipe" => {
            let event: Option<Value> = serde_json::from_str(&process.stdout).ok();
            if process.status != 0
                || !process.stderr.is_empty()
                || !event.is_some_and(|event| {
                    event["event"]["marker"] == "synthetic input" && event["pipe"] == true
                })
            {
                problems.push("event/pipe contract changed".into());
            }
        }
        "large-reason" => {
            if process.status != 2
                || !process.stdout.is_empty()
                || process.stderr != format!("{}\n", "x".repeat(131072))
                || result.producer_bytes != 131073
            {
                problems.push("large reason/status did not pass byte-exactly".into());
            }
        }
        _ => {
            let marker = match fault {
                "no-reason" => "reason_missing",
                "dependency-failure" => "probe_fault",
                _ => "checker_incomplete",
            };
            if process.status != 2
                || !process.stdout.is_empty()
                || !process
                    .stderr
                    .starts_with(&format!("[error:agent-guard/{marker}] "))
            {
                problems.push("operational failure did not deny".into());
            }
            if ["synthetic checker panic", "panicked at", "stack backtrace:"]
                .iter()
                .any(|s| process.stderr.contains(s))
            {
                problems.push("an abandoned check leaked partial output or stack".into());
            }
            if fault == "slow-reason"
                && (process.milliseconds <= 2500.0 || process.milliseconds >= 3500.0)
            {
                problems.push("entry deadline changed".into());
            }
        }
    }
    problems
}
pub fn execute_fault(entry: &Path, home: &Path, body: &[u8]) -> Result<LifecycleResult> {
    let mut result = LifecycleResult::default();
    let observed = run_process(
        &[
            entry.to_string_lossy().into(),
            "--runtime".into(),
            "codex".into(),
        ],
        body,
        home,
        &[
            ("HOME".into(), home.to_string_lossy().into()),
            ("PATH".into(), "/usr/bin:/bin".into()),
        ],
        Duration::from_secs(8),
        |_| {
            let file = fs::File::open(home.join("processes.jsonl"))?;
            for record in serde_json::Deserializer::from_reader(file).into_iter::<ProcessRecord>() {
                result.processes.push(record?);
            }
            Ok(())
        },
    );
    match observed {
        Ok(process) => result.process = process,
        Err(cause) => {
            if let Some(failure) = cause.downcast_ref::<ProcessFailure>() {
                result.process = failure.process.clone();
            }
            return Err(Box::new(LifecycleFailure { result, cause }));
        }
    }
    match fs::read_to_string(home.join("producer-bytes")) {
        Ok(bytes) => result.producer_bytes = bytes.parse()?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    Ok(result)
}
pub struct LifecycleOptions {
    pub source: PathBuf,
    pub output: PathBuf,
    pub cargo: String,
    pub control: String,
}

mod driver;
pub use driver::run_lifecycle;
