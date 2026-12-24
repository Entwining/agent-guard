//! A denial's skeleton: the denied call reduced, through the guard's own
//! parser and evaluation, to its programs, flags, pipe consumers and the
//! protection classes of its targets, so that calls of one shape share a key.

use agent_guard_rust::{
    Context, Event, Outcome,
    adapters::Consumer,
    evaluate,
    filesystem::{self, Metadata, Probe, Protection},
    record::Direction,
    shell::{self, CommandRecord},
};
use serde_json::{Value, json};
use std::{
    cell::Cell,
    collections::BTreeSet,
    io,
    path::{Path, PathBuf},
};

pub struct Shape {
    pub key: String,
    /// The current build's decision on the same call.
    pub verdict: String,
    /// The path or program the denial named, recorded or re-derived.
    pub trigger: Option<String>,
    /// The evaluated call text, for samples.
    pub command: String,
}

/// Answers every probe with "no such entry", so a re-evaluation touches no
/// file and does not depend on what this machine holds today.
struct NoProbe;

impl Probe for NoProbe {
    fn read_link(&mut self, _: &Path) -> io::Result<Option<PathBuf>> {
        Ok(None)
    }
    fn stat(&mut self, _: &Path) -> io::Result<Option<Metadata>> {
        Ok(None)
    }
}

pub fn shape(row: &Value, home: &str) -> Shape {
    let text = |key: &str| row[key].as_str().unwrap_or_default();
    let reason = text("reason");
    let recorded = recorded_trigger(text("result"));
    let Some(consumer) = consumer(text("agent")) else {
        return opaque(row, "unknown agent", recorded);
    };
    let calls = calls(text("tool"), text("input"));
    let cwd = text("cwd");
    let evaluated: Vec<_> = calls
        .into_iter()
        .map(|(tool, input)| {
            let (verdict, trigger) = verdict(consumer, &tool, &input, cwd, home);
            (tool, input, verdict, trigger)
        })
        .collect();
    // A Codex batch runs several commands and records one denial. The
    // denied one is the first the current build denies for the same rule,
    // else one naming the recorded trigger, else any it denies, else the
    // only one; failing all, the batch is read as one script.
    let chosen = evaluated
        .iter()
        .position(|(.., verdict, _)| verdict == &format!("deny:{reason}"))
        .or_else(|| {
            recorded.as_deref().and_then(|trigger| {
                evaluated.iter().position(|(_, input, ..)| {
                    input
                        .as_object()
                        .into_iter()
                        .flat_map(|o| o.values())
                        .filter_map(Value::as_str)
                        .any(|text| mentions(text, trigger, home))
                })
            })
        })
        .or_else(|| {
            evaluated
                .iter()
                .position(|(.., verdict, _)| verdict.starts_with("deny:"))
        })
        .or_else(|| (evaluated.len() == 1).then_some(0));
    let joined;
    let (tool, input, verdict, current) = match chosen {
        Some(i) => &evaluated[i],
        None if !evaluated.is_empty() => {
            let script: Vec<_> = evaluated
                .iter()
                .filter_map(|(_, input, ..)| input["cmd"].as_str())
                .collect();
            joined = (
                "exec_command".to_owned(),
                json!({"cmd": script.join("\n")}),
                "unknown".to_owned(),
                None,
            );
            &joined
        }
        None => return opaque(row, "call not located", recorded),
    };
    let trigger = recorded.or_else(|| current.clone());
    let body = match input
        .get("command")
        .or_else(|| input.get("cmd"))
        .and_then(Value::as_str)
    {
        Some(source) => shell_shape(
            source,
            cwd,
            home,
            consumer != Consumer::Pi,
            trigger.as_deref(),
        ),
        None => tool_shape(tool, input, cwd, home),
    };
    let class = trigger
        .as_deref()
        .map_or("none".to_owned(), |t| trigger_class(t, cwd, home));
    // A call whose shape could not be located carries no comparable
    // structure, so it keys on the denial itself and is labeled alone.
    let body = if body.starts_with("shell (") {
        format!("{body} @ {}", identity(row))
    } else {
        body
    };
    Shape {
        key: format!("{reason} | {body} | trigger={class}"),
        verdict: verdict.clone(),
        trigger,
        command: input
            .get("command")
            .or_else(|| input.get("cmd"))
            .and_then(Value::as_str)
            .map_or_else(|| input.to_string(), str::to_owned),
    }
}

fn opaque(row: &Value, why: &str, trigger: Option<String>) -> Shape {
    Shape {
        key: format!(
            "{} | ({why}) @ {}",
            row["reason"].as_str().unwrap_or_default(),
            identity(row)
        ),
        verdict: "unknown".into(),
        trigger,
        command: String::new(),
    }
}

fn identity(row: &Value) -> String {
    let session = row["session_id"].as_str().unwrap_or_default();
    format!("{}:{}", session.get(..13).unwrap_or(session), row["line"])
}

fn consumer(agent: &str) -> Option<Consumer> {
    match agent {
        "claude" => Some(Consumer::Claude),
        "codex" => Some(Consumer::Codex),
        "pi" => Some(Consumer::Pi),
        _ => None,
    }
}

/// The calls a recorded tool input stands for: itself, or for a Codex
/// code-mode `exec` script, each `exec_command` it makes.
fn calls(tool: &str, input: &str) -> Vec<(String, Value)> {
    let value: Value = serde_json::from_str(input).unwrap_or_else(|_| json!({}));
    match (tool, value) {
        ("exec", Value::String(script)) => js_commands(&script)
            .into_iter()
            .map(|cmd| ("exec_command".to_owned(), json!({ "cmd": cmd })))
            .collect(),
        (_, value) => vec![(tool.to_owned(), value)],
    }
}

fn verdict(
    consumer: Consumer,
    tool: &str,
    input: &Value,
    cwd: &str,
    home: &str,
) -> (String, Option<String>) {
    let bytes = json!({"tool_name": tool, "tool_input": input, "cwd": cwd})
        .to_string()
        .into_bytes();
    let context = Context {
        consumer,
        home: home.to_owned(),
        user: None,
        cwd: cwd.to_owned(),
        zsh_executor: consumer != Consumer::Pi,
        config_dirs: Vec::new(),
        workflow_rules: Vec::new(),
        claude_sandbox_git: false,
        credential_dirs: Vec::new(),
        declaration_paths: Vec::new(),
        shell_observation_entries: Cell::new(0),
    };
    let result = evaluate(Event {
        bytes: &bytes,
        context: &context,
        probe: &mut NoProbe,
    });
    match result {
        Err(error) => (format!("error:{:?}", error.kind), None),
        Ok(evaluation) => match evaluation.outcome {
            Outcome::ProtectedDenial { reason, .. } => {
                (format!("deny:{}", reason.rule.id()), reason.trigger)
            }
            Outcome::Refused(cause) => (format!("refuse:{}", cause.id()), None),
            Outcome::NoObjection
            | Outcome::SoftAdvice(_)
            | Outcome::CoverageInsufficient { .. } => ("allow".into(), None),
        },
    }
}

fn recorded_trigger(result: &str) -> Option<String> {
    let start = result.rfind("Triggered by `")? + "Triggered by `".len();
    let end = result[start..].find('`')?;
    Some(result[start..start + end].to_owned())
}

/// Whether `text` names `trigger`, spelled from the root or from `~`.
pub fn mentions(text: &str, trigger: &str, home: &str) -> bool {
    let tilde = trigger.strip_prefix(home).map(|rest| format!("~{rest}"));
    text.contains(trigger) || tilde.is_some_and(|t| t.len() > 1 && text.contains(&t))
}

fn trigger_class(trigger: &str, cwd: &str, home: &str) -> String {
    if trigger.contains('/') {
        path_class(trigger, cwd, home, false)
            .unwrap_or("path")
            .to_owned()
    } else {
        "program".to_owned()
    }
}

fn path_class(word: &str, cwd: &str, home: &str, globs: bool) -> Option<&'static str> {
    let path = filesystem::normalize(word, cwd, home);
    match filesystem::lexical(&path, home) {
        Some(Protection::AppData) => Some("appdata"),
        Some(Protection::Credential) => Some("credential"),
        Some(Protection::SshPrivate) => Some("ssh"),
        Some(Protection::Environment) => Some("env"),
        None if filesystem::broad_root(&path, home, globs) => Some("broad"),
        None => None,
    }
}

/// Protection classes named inside a word that is code or data rather than
/// a path, such as an inline script or a search pattern.
fn embedded_classes(text: &str, cwd: &str, home: &str) -> BTreeSet<String> {
    text.split(|c: char| !(c.is_alphanumeric() || "._~/-".contains(c)))
        .filter(|token| token.starts_with(['.', '~', '/']) && token.len() > 1)
        .filter_map(|token| path_class(token, cwd, home, false))
        .filter(|class| *class != "broad")
        .map(|class| format!("code:{class}"))
        .collect()
}

fn word_classes(text: &str, globs: bool, cwd: &str, home: &str) -> BTreeSet<String> {
    if text.contains(char::is_whitespace) || text.contains(['(', '\'', '"', ';', '=']) {
        embedded_classes(text, cwd, home)
    } else {
        path_class(text, cwd, home, globs)
            .map(str::to_owned)
            .into_iter()
            .collect()
    }
}

fn tool_shape(tool: &str, input: &Value, cwd: &str, home: &str) -> String {
    let field = |key: &str| input.get(key).and_then(Value::as_str);
    let class = |key: &str| {
        field(key).map_or("-".to_owned(), |path| {
            let classes = word_classes(path, path.contains('*'), cwd, home);
            if classes.is_empty() {
                "path".to_owned()
            } else {
                classes.into_iter().collect::<Vec<_>>().join("+")
            }
        })
    };
    let name = tool.to_lowercase();
    match name.as_str() {
        "read" | "write" | "edit" => format!(
            "{name} {}",
            class(if input.get("file_path").is_some() {
                "file_path"
            } else {
                "path"
            })
        ),
        "grep" | "glob" | "find" | "ls" => format!(
            "{name} path={} glob={} pattern={}",
            class("path"),
            if field("glob").is_some() { "set" } else { "-" },
            class("pattern")
        ),
        _ => name,
    }
}

fn shell_shape(source: &str, cwd: &str, home: &str, zsh: bool, trigger: Option<&str>) -> String {
    let Ok(observation) = shell::observe(source, home, cwd, zsh) else {
        return "shell (unparsed)".into();
    };
    let commands = &observation.script.commands;
    // `cd` only moves the shell; the command after it carries the effect.
    let named: Vec<_> = commands
        .iter()
        .filter_map(|c| name(c).map(|n| (c, n)))
        .filter(|(_, n)| !["cd", "pushd", "popd"].contains(n))
        .collect();
    let shapes: Vec<_> = named
        .iter()
        .map(|(c, n)| (*c, command_shape(c, n, commands, home)))
        .collect();
    let mut chosen: BTreeSet<_> = trigger.map_or_else(BTreeSet::new, |t| {
        shapes
            .iter()
            .filter(|(c, _)| names_trigger(c, t, home))
            .map(|(_, s)| s.text.clone())
            .collect()
    });
    if chosen.is_empty() {
        chosen = shapes
            .iter()
            .filter(|(_, s)| s.classed)
            .map(|(_, s)| s.text.clone())
            .collect();
    }
    if chosen.is_empty() {
        return "shell (no target)".into();
    }
    format!(
        "shell {}",
        chosen.into_iter().collect::<Vec<_>>().join(" ; ")
    )
}

struct CommandShape {
    text: String,
    classed: bool,
}

fn basename(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

/// The program's name, or for a wrapper run alone, such as `env`, the
/// wrapper's.
fn name(command: &CommandRecord) -> Option<&str> {
    match command.program {
        Some(p) => Some(basename(&command.argv[p].text)),
        None => command.wrappers.last().map(|w| basename(w)),
    }
}

/// Whether the command names the trigger program, or reaches the trigger
/// path: an operand at or above it, or inside it unless it is a broad root,
/// below which every path lies.
fn names_trigger(command: &CommandRecord, trigger: &str, home: &str) -> bool {
    if !trigger.contains('/') {
        return name(command) == Some(trigger)
            || command.wrappers.iter().any(|w| basename(w) == trigger);
    }
    let broad = filesystem::broad_root(trigger, home, false);
    let related = |path: &str| {
        let path = path
            .split(['*', '?', '[', '{'])
            .next()
            .unwrap_or(path)
            .trim_end_matches('/');
        !path.is_empty() && (within(trigger, path) || (!broad && within(path, trigger)))
    };
    command
        .argv
        .iter()
        .map(|w| filesystem::normalize(&w.text, &command.cwd, home))
        .any(|p| related(&p))
        || command
            .redirects
            .iter()
            .any(|r| related(&filesystem::normalize(&r.target, &command.shell_cwd, home)))
}

fn within(path: &str, dir: &str) -> bool {
    dir.is_empty()
        || path == dir
        || path
            .strip_prefix(dir)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn command_shape(
    command: &CommandRecord,
    program: &str,
    all: &[CommandRecord],
    home: &str,
) -> CommandShape {
    let (flags, operands) = options(command);
    let mut classes = BTreeSet::new();
    for word in operands {
        let found = word_classes(&word.text, word.globs, &command.cwd, home);
        // An unclassed path pattern still selects entries at run time.
        if found.is_empty() && word.globs && word.text.contains('/') {
            classes.insert("glob".into());
        }
        classes.extend(found);
    }
    for redirect in &command.redirects {
        let found = word_classes(&redirect.target, redirect.globs, &command.shell_cwd, home);
        let mark = if redirect.direction == Direction::Out {
            ">"
        } else {
            "<"
        };
        classes.extend(found.into_iter().map(|class| format!("{mark}{class}")));
    }
    // A pipe consumer's options, such as `grep -c` or `cut -f1`, decide
    // what of the stream reaches the output.
    let mut consumers: Vec<String> = Vec::new();
    if let Some(stage) = command.pipeline {
        for other in all.iter().filter(|o| {
            o.pipeline
                .is_some_and(|o| o.pipeline == stage.pipeline && o.index > stage.index)
        }) {
            let mut consumer = vec!["|".to_owned(), name(other).unwrap_or("?").to_owned()];
            consumer.extend(options(other).0);
            let consumer = consumer.join(" ");
            if !consumers.contains(&consumer) {
                consumers.push(consumer);
            }
        }
    }
    let wrappers = command.wrappers.len() - usize::from(command.program.is_none());
    let mut parts: Vec<String> = command.wrappers[..wrappers]
        .iter()
        .map(|w| format!("{}>", basename(w)))
        .collect();
    parts.push(program.to_owned());
    parts.extend(flags);
    parts.extend(classes.iter().map(|c| format!("<{c}>")));
    parts.extend(consumers);
    if command.nested {
        parts.push("[nested]".into());
    }
    CommandShape {
        text: parts.join(" "),
        classed: !classes.is_empty(),
    }
}

/// A command's option names, without values except a single digit, such
/// as a `find -maxdepth` depth, that can decide what it reaches; and its
/// other words.
fn options(command: &CommandRecord) -> (BTreeSet<String>, Vec<&shell::Word>) {
    let mut flags = BTreeSet::new();
    let mut operands = Vec::new();
    let mut options_done = false;
    let mut words = command
        .argv
        .iter()
        .skip(command.program.map_or(1, |p| p + 1))
        .peekable();
    while let Some(word) = words.next() {
        let text = word.text.as_str();
        if text == "--" {
            options_done = true;
        } else if !options_done
            && text.starts_with('-')
            && text.len() > 1
            && !text.contains([' ', '/'])
        {
            let mut flag = text
                .split('=')
                .next()
                .unwrap_or(text)
                .trim_end_matches(|c: char| c.is_ascii_digit())
                .to_owned();
            if let Some(depth) = words
                .next_if(|next| next.text.len() == 1 && next.text.as_bytes()[0].is_ascii_digit())
            {
                flag = format!("{flag}={}", depth.text);
            }
            flags.insert(flag);
        } else {
            operands.push(word);
        }
    }
    (flags, operands)
}

/// The command strings of `exec_command` calls in a Codex code-mode script.
fn js_commands(script: &str) -> Vec<String> {
    let mut commands = Vec::new();
    let mut rest = script;
    while let Some(at) = rest.find("cmd") {
        let before = rest[..at].chars().next_back();
        let after = rest[at + 3..].trim_start_matches(['"', '\'']).trim_start();
        rest = &rest[at + 3..];
        if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
            continue;
        }
        if let Some(value) = after.strip_prefix(':').map(str::trim_start)
            && let Some(text) = js_string(value)
        {
            commands.push(text);
        }
    }
    commands
}

fn js_string(source: &str) -> Option<String> {
    let mut chars = source.chars();
    let quote = chars.next().filter(|q| ['"', '\'', '`'].contains(q))?;
    let mut text = String::new();
    while let Some(c) = chars.next() {
        match c {
            c if c == quote => return Some(text),
            '\\' => match chars.next()? {
                'n' => text.push('\n'),
                't' => text.push('\t'),
                'r' => text.push('\r'),
                '\n' => {}
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    text.push(
                        u32::from_str_radix(&hex, 16)
                            .ok()
                            .and_then(char::from_u32)?,
                    );
                }
                other => text.push(other),
            },
            c => text.push(c),
        }
    }
    None
}
