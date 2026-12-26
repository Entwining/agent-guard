use crate::record::{Command, Handoff, WalkRun, Word};

pub(super) struct InputSource {
    pub source: String,
    pub cwd: String,
    pub in_tool_shell: bool,
}

pub(super) fn unescape(text: &str, operand: bool) -> String {
    let text = text.split_once("\\c").map_or(text, |(before, _)| before);
    let bytes = text.as_bytes();
    let mut output = String::new();
    let mut at = 0;
    while at < text.len() {
        if bytes[at] == b'\\'
            && let Some(next) = bytes.get(at + 1)
        {
            let simple = match next {
                b'n' => Some('\n'),
                b't' => Some('\t'),
                b'\\' => Some('\\'),
                _ => None,
            };
            if let Some(character) = simple {
                output.push(character);
                at += 2;
                continue;
            }
            let (start, limit, radix) = match next {
                b'x' => (at + 2, 2, 16),
                b'u' => (at + 2, 4, 16),
                b'U' => (at + 2, 8, 16),
                b'0'..=b'7' => (at + 1, if operand && *next == b'0' { 4 } else { 3 }, 8),
                _ => (at + 1, 0, 8),
            };
            let mut end = start;
            while end < bytes.len() && end - start < limit && (bytes[end] as char).is_digit(radix) {
                end += 1;
            }
            if end > start {
                let value = u64::from_str_radix(&text[start..end], radix).unwrap_or(0);
                output.push(if value == 0 {
                    '\n'
                } else {
                    char::from_u32((value & 65535) as u32).unwrap_or(char::REPLACEMENT_CHARACTER)
                });
                at = end;
                continue;
            }
        }
        let Some(character) = text[at..].chars().next() else {
            break;
        };
        output.push(character);
        at += character.len_utf8();
    }
    output
}

pub(super) fn printf_output(args: &[Word]) -> Option<String> {
    let args = if args.first().is_some_and(|w| w == "--") {
        &args[1..]
    } else {
        args
    };
    let Some(format) = args.first() else {
        return Some(String::new());
    };
    let bytes = format.as_bytes();
    let mut pieces = Vec::new();
    let mut from = 0;
    let mut at = 0;
    while at + 1 < bytes.len() {
        if bytes[at] == b'%' && matches!(bytes[at + 1], b's' | b'b' | b'%') {
            pieces.push(&format[from..at]);
            pieces.push(&format[at..at + 2]);
            at += 2;
            from = at;
        } else {
            at += 1;
        }
    }
    pieces.push(&format[from..]);
    if pieces
        .iter()
        .any(|p| p.contains('%') && !["%s", "%b", "%%"].contains(p))
    {
        return None;
    }
    let converts = pieces.iter().any(|p| ["%s", "%b"].contains(p));
    let mut operands = args[1..].iter();
    let mut output = String::new();
    loop {
        for piece in &pieces {
            match *piece {
                "%%" => output.push('%'),
                "%s" | "%b" => {
                    let value = operands.next().map_or("", Word::as_str);
                    if *piece == "%b" {
                        output.push_str(&unescape(value, true));
                    } else {
                        output.push_str(value);
                    }
                }
                literal => output.push_str(&unescape(literal, false)),
            }
        }
        if !converts || operands.len() == 0 {
            break;
        }
    }
    Some(output)
}

fn name(command: &Command) -> Option<&str> {
    command
        .program
        .and_then(|i| command.argv.get(i))
        .map(|w| w.rsplit('/').next().unwrap_or(w))
}

fn producer(commands: &[Command]) -> Option<(&Command, usize)> {
    commands.iter().find_map(|command| {
        command
            .program
            .filter(|_| matches!(name(command), Some("echo" | "printf")))
            .map(|index| (command, index))
    })
}

fn fields(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c| matches!(c, '\u{9}'..='\u{d}' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}'))
        .filter(|s| !s.is_empty())
}

fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}
fn strip(text: &str) -> String {
    text.replace(['\'', '"', '\\'], "")
}

pub(super) fn xargs_commands(command: &Command, items: &[String]) -> Vec<InputSource> {
    let Some(index) = command.program else {
        return Vec::new();
    };
    let argv = &command.argv[index..];
    let sources = if let Some(Handoff::Replaced(marker) | Handoff::Inserted { marker, .. }) =
        &command.handoff
    {
        let mut sources = Vec::new();
        for item in items {
            for value in [item.clone(), strip(item)] {
                sources.push(
                    argv.iter()
                        .map(|w| {
                            if w.contains(marker) {
                                quote(&w.replace(marker, &value))
                            } else {
                                w.raw.clone()
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(" "),
                );
            }
        }
        sources
    } else {
        let mut words = vec![
            argv.iter()
                .map(|w| w.raw.as_str())
                .collect::<Vec<_>>()
                .join(" "),
        ];
        for item in items {
            for value in fields(item) {
                words.extend([quote(value), quote(&strip(value))]);
            }
        }
        vec![words.join(" ")]
    };
    sources
        .into_iter()
        .map(|source| InputSource {
            source,
            cwd: command.cwd.clone(),
            in_tool_shell: command.in_tool_shell,
        })
        .collect()
}

// Rex can run the argv that jq puts in its JSON input. Inspect a literal
// shell invocation in a fresh scope, keeping the other operands as reads.
pub(super) fn rex_shell(producer: &mut Command, consumer: &Command) -> Option<InputSource> {
    use crate::targets::{ShellSource, filter, shell_invocation};
    if name(producer) != Some("jq")
        || name(consumer) != Some("rex")
        || !producer.exact_argv()
        || !consumer
            .argv
            .iter()
            .any(|w| w.contains("rex.exec.session(rex.args.argv"))
    {
        return None;
    }
    let args = &mut producer.argv[producer.program? + 1..];
    let (start, cwd) = filter("jq", args, false).1?;
    let cwd = args[cwd].exact()?.to_owned();
    let (program, options) = args[start..].split_first_mut()?;
    let shell = program.exact()?.rsplit('/').next()?;
    let invocation = shell_invocation(shell, options).filter(|invocation| invocation.posix)?;
    let ShellSource::Code(Some(index)) = invocation.source else {
        return None;
    };
    let source = options[index].exact()?.to_owned();
    options[index].role = crate::record::Role::ObservedShellCode;
    Some(InputSource {
        source,
        cwd,
        in_tool_shell: false,
    })
}

pub(super) fn xargs_replacements(left: &[Command], right: &[Command]) -> Vec<InputSource> {
    let Some((first, first_index)) = producer(left) else {
        return Vec::new();
    };
    let Some(command) = right
        .iter()
        .find(|c| c.program.is_some() && c.wrappers.iter().any(|w| w == "xargs"))
    else {
        return Vec::new();
    };
    let mut sources = Vec::new();
    for producer in left.iter().filter(|c| {
        c.pipeline.map(|stage| stage.pipeline) == first.pipeline.map(|stage| stage.pipeline)
            && matches!(name(c), Some("printf" | "echo"))
            && c.program.is_some_and(|index| {
                c.argv[..=index]
                    .iter()
                    .map(|word| &word.raw)
                    .eq(first.argv[..=first_index].iter().map(|word| &word.raw))
            })
    }) {
        let Some(index) = producer.program else {
            continue;
        };
        let args = &producer.argv[index + 1..];
        let items: Vec<String> = if name(producer) == Some("printf") {
            let Some(output) = printf_output(args) else {
                continue;
            };
            output
                .split('\n')
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect()
        } else {
            args.iter()
                .filter(|w| !w.starts_with('-'))
                .map(|w| unescape(w, true))
                .collect()
        };
        sources.extend(xargs_commands(command, &items));
    }
    sources
}

pub(super) fn xargs_here_input(command: &Command, body: &str) -> Vec<InputSource> {
    xargs_commands(
        command,
        &fields(body).map(str::to_owned).collect::<Vec<_>>(),
    )
}

/// Hands the names that find, fd or a ripgrep file listing prints to an
/// xargs consumer, whose reads are then bounded by their name filters.
pub(super) fn mark_walked_input(left: &[Command], right: &mut [Command]) {
    let walkers: Vec<_> = left
        .iter()
        .filter_map(|c| {
            let program = name(c).filter(|name| matches!(*name, "find" | "fd" | "rg"))?;
            Some(WalkRun {
                program: program.to_owned(),
                cwd: c.cwd.clone(),
                args: c.argv[c.program? + 1..].to_vec(),
            })
        })
        .collect();
    if walkers.is_empty() {
        return;
    }
    for command in right {
        if command.wrappers.iter().any(|w| w == "xargs") {
            command.items = Some(walkers.clone());
        }
    }
}
