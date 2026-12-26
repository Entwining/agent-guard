use super::super::*;
use super::read;

mod filters;
mod grammars;
pub(crate) use filters::{Intake, intake};

pub(super) fn listing(args: &[Word], cwd: &str, host: HostFacts<'_>, effects: &mut Effects) {
    effects.independent_arguments = independent_operands(args, args);
    let mut recursive = false;
    let mut entries = false;
    let mut options = true;
    let mut paths = Vec::new();
    for arg in args {
        if options && arg == "--" {
            options = false;
        } else if options && arg.starts_with('-') && arg.len() > 1 {
            let short = !arg.starts_with("--");
            recursive |= arg == "--recursive" || short && arg.contains('R');
            entries |= arg == "--directory" || short && arg.contains('d');
        } else {
            paths.push(arg);
        }
    }
    let implicit = Word::literal(cwd.to_owned());
    if paths.is_empty() {
        paths.push(&implicit);
    }
    for path in paths {
        // `-d` shows each operand itself rather than its contents.
        let mut target = read(path, cwd, host, recursive && !entries);
        target.effect = if entries { Effect::Meta } else { Effect::List };
        effects.targets.push(target);
    }
}

/// A reader of the files its operands name, none of which it takes as an
/// `@FILE` convention.
pub(super) fn files(
    program: &str,
    args: &[Word],
    command: &CommandRecord,
    cwd: &str,
    host: HostFacts<'_>,
    effects: &mut Effects,
) -> Operands {
    effects.independent_arguments = independent_operands(args, args);
    if command.unresolved() {
        effects.gaps.push(CoverageGap::UnresolvedTarget);
    }
    Operands {
        literal: true,
        ..options(program, args, Walk::None, cwd, host, effects)
    }
}

/// The words the filter owns and the offsets of a forwarded argv and cwd.
pub(crate) fn filter(
    program: &str,
    args: &[Word],
    shown: bool,
) -> (Vec<usize>, Option<(usize, usize)>) {
    // The command-line filter is data.
    let mut claimed: Vec<usize> = Vec::new();
    let mut positional = Vec::new();
    let mut data_from = None;
    let mut cwd = None;
    let mut options = true;
    let mut index = 0;
    while let Some(word) = args.get(index) {
        index += 1;
        let Some(arg) = word.exact() else {
            if !options || !word.option_unknown() {
                positional.push((index - 1, word));
                continue;
            }
            // Runtime text could be an option that consumes later words or,
            // like `-f`, makes the first operand a file.
            claimed.retain(|&index| args[index].fixed_position);
            return (claimed, None);
        };
        if !options || !arg.starts_with('-') {
            positional.push((index - 1, word));
            continue;
        }
        if arg == "--" {
            options = false;
            continue;
        }
        if program == "jq" && matches!(arg, "--args" | "--jsonargs") {
            data_from.get_or_insert(index);
            continue;
        }
        // -f, alone or in a short-option group, and --run-tests make the
        // first operand a file to read rather than the filter.
        if ["--from-file", "--run-tests"].contains(&arg)
            || !arg.starts_with("--") && !arg.starts_with("-L") && arg.contains('f')
        {
            return (Vec::new(), None);
        }
        // An option value is never the filter; the files named by
        // --slurpfile, --rawfile and -L stay readable operands.
        let (values, data) = match (program, arg) {
            ("jq", "--arg") => {
                if args.get(index).and_then(Word::exact) == Some("cwd") {
                    cwd = Some(index + 1);
                }
                (2, 2)
            }
            ("jq", "--argjson") => (2, 2),
            ("jq", "--slurpfile" | "--rawfile") => (2, 1),
            ("jq", "--indent") => (1, 1),
            ("jq", "-L" | "--library-path") => (1, 0),
            _ => (0, 0),
        };
        claimed.extend(index..(index + data).min(args.len()));
        index += values;
    }
    let mut operands = positional.into_iter();
    let first = operands.next();
    let filter = match first {
        Some((_, arg)) if program == "yq" => match arg.exact() {
            Some("eval" | "e" | "eval-all" | "ea") => operands.next(),
            Some(_) => first,
            // Runtime text could name a subcommand.
            None => None,
        },
        _ => first,
    };
    if let Some((index, _)) = filter {
        claimed.push(index);
    }
    let argv = data_from.and_then(|start| {
        let (at, expression) = filter?;
        (at < start
            && args[start - 1] == "--args"
            && args.get(start)?.exact()? == "--"
            && expression.exact()?.contains("$ARGS.positional"))
        .then_some((start + 1, cwd?))
    });
    // A consumer can turn the data back into reads. Only exempt values
    // shown to the caller or code the shell evaluator already inspected.
    claimed.extend(operands.filter_map(|(index, word)| {
        (index >= data_from? && (shown || word.role == Role::ObservedShellCode)).then_some(index)
    }));
    claimed.retain(|&index| args[index].fixed_position);
    (claimed, argv)
}

/// The generic operand roles of a reader whose operands `walk` reads: the
/// options of a modelled grammar claim their words and take the roles it
/// declares, and its operands are literal names.
pub(super) fn options(
    program: &str,
    args: &[Word],
    walk: Walk,
    cwd: &str,
    host: HostFacts<'_>,
    effects: &mut Effects,
) -> Operands {
    let grammar = match program {
        "sed" => &grammars::SED,
        "awk" => &grammars::AWK,
        "sort" => &grammars::SORT,
        "diff" => &grammars::DIFF,
        "base64" => &grammars::BASE64,
        "hexdump" => &grammars::HEXDUMP,
        "openssl" if args.first().and_then(Word::exact) == Some("x509") => &grammars::OPENSSL_X509,
        "openssl" => &grammars::OPENSSL,
        "sqlite3" => &grammars::SQLITE3,
        _ => {
            return Operands {
                walk,
                claimed: Vec::new(),
                literal: false,
            };
        }
    };
    let binding = crate::options::bind(args, grammar);
    // macOS sed takes the word after a separate `-i` as its backup suffix,
    // and agents pass an empty one; only that spelling is modelled.
    let suffix = (program == "sed" && binding.has("-i"))
        .then(|| binding.operands.first().copied())
        .flatten()
        .filter(|&index| index > 0 && args[index - 1].exact() == Some("-i"))
        .filter(|&index| args[index].exact() == Some(""));
    // Without a script option, sed's first operand is its script.
    let script = (program == "sed"
        && !binding
            .values
            .iter()
            .any(|bound| ["-e", "--expression", "-f", "--file"].contains(&bound.name)))
    .then(|| binding.operands.get(usize::from(suffix.is_some())).copied())
    .flatten();
    // An in-place edit, with BSD sed's `-I` as with `-i`, rewrites each file
    // it reads.
    if program == "sed"
        && ["-i", "--in-place", "-I"]
            .iter()
            .any(|name| binding.has(name) || binding.values.iter().any(|bound| bound.name == *name))
    {
        effects.targets.extend(
            binding
                .operands
                .iter()
                .filter(|&&index| Some(index) != script)
                .map(|&index| {
                    Target::from_word(&args[index], cwd, host, Effect::Write, Walk::None)
                }),
        );
    }
    // sqlite3 opens its first operand and runs the others as SQL.
    let sql: Vec<usize> = if program == "sqlite3" {
        binding.operands.iter().skip(1).copied().collect()
    } else {
        Vec::new()
    };
    // The sqlite3 shell opens a `file:` URI database at the path it names,
    // or in memory.
    let uri = (program == "sqlite3")
        .then(|| binding.operands.first().copied())
        .flatten()
        .filter(|&index| !args[index].globs && !args[index].shell_matches)
        .and_then(|index| {
            let database = sqlite_uri(&args[index].text)?;
            if let Some(path) = database {
                effects.targets.push(Target::from_word(
                    &args[index].with_text(path),
                    cwd,
                    host,
                    Effect::Read,
                    walk,
                ));
            }
            Some(index)
        });
    let mut claimed = option_targets(args, binding, walk, cwd, host, effects);
    claimed.extend(script);
    claimed.extend(sql);
    claimed.extend(uri);
    Operands {
        walk,
        claimed,
        literal: true,
    }
}

/// What an SQLite URI filename opens: `None` when the text is a plain file
/// name, as is any spelling but a lowercase `file:`, and otherwise the
/// decoded path after its authority, or no file for an in-memory database.
fn sqlite_uri(text: &str) -> Option<Option<String>> {
    let uri = text.strip_prefix("file:")?;
    let (uri, _) = uri.split_once('#').unwrap_or((uri, ""));
    let (path, query) = uri.split_once('?').unwrap_or((uri, ""));
    // SQLite decodes each parameter and applies each `mode` in turn, so the
    // last one decides.
    if query
        .rsplit('&')
        .map(crate::filesystem::decode_percent)
        .find_map(|parameter| parameter.strip_prefix("mode=").map(str::to_owned))
        .is_some_and(|mode| mode == "memory")
    {
        return Some(None);
    }
    let path = path.strip_prefix("//").map_or(path, |authority| {
        authority.find('/').map_or("", |at| &authority[at..])
    });
    Some((!path.is_empty()).then(|| crate::filesystem::decode_percent(path)))
}

pub(super) fn unknown(program: &str, args: &[Word], effects: &mut Effects) {
    effects.gaps.push(CoverageGap::UnknownProgram {
        program: program.to_owned(),
    });
    // Unknown width cannot move independent operands between roles
    // unless a candidate can become an option or consume its value.
    effects.independent_arguments = !modelled_program(program)
        && independent_operands(args, args)
        && args
            .iter()
            .all(|word| !word.cardinality_unknown || matches!(word.role, Role::Arg | Role::Path));
}
