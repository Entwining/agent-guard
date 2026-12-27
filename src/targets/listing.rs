use super::*;
use crate::record::{Handoff, WalkRun};
use std::collections::BTreeMap;

/// What a listing's arguments say about its walk.
struct Listing {
    /// The paths it walks.
    paths: Vec<Word>,
    /// The directory it resolves them in.
    base: String,
    /// Where an fd command to run starts.
    child_at: Option<usize>,
    /// Whether one run of that command receives several names: `-X`
    /// without `--batch-size 1`.
    several: bool,
    /// Whether it shows hidden names.
    hidden: bool,
    /// Where a find expression starts.
    expression: usize,
    /// The names its filters let through to each command and to its output.
    bounds: Option<find::Bounds>,
    /// An unmatched fd glob can select a name without bounding every match.
    possible: Option<String>,
}

pub(super) fn infer_listing(
    program: &str,
    args: &[Word],
    command: &CommandRecord,
    cwd: &str,
    host: HostFacts<'_>,
    effects: &mut Effects,
    depth: usize,
) {
    let Listing {
        paths,
        base,
        child_at,
        several,
        hidden,
        expression,
        bounds,
        possible,
    } = listing_arguments(program, args, cwd, host, effects);
    if program == "find" {
        find_outputs(args, expression, cwd, host, effects);
    }
    let deleted = bounds.as_ref().and_then(|bounds| bounds.deleted.as_ref());
    // The names a find prints are what it examined, so a bounded find whose
    // output only the agent sees examines its paths, or lists them, as `ls`
    // does.
    let reach = bounds
        .as_ref()
        .and_then(|bounds| bounds.reach)
        .filter(|_| command.shown);
    let (effect, walk) = match reach {
        Some(0) => (Effect::Meta, Walk::None),
        Some(1) => (Effect::List, Walk::None),
        _ => (Effect::List, Walk::Visible),
    };
    for path in &paths {
        let mut target = Target::from_word(path, cwd, host, effect, walk);
        if let Some(deleted) = deleted {
            target.removes = true;
            target.bounds = deleted.names.as_ref().map(|names| {
                names
                    .iter()
                    .map(|name| root_path_bound(name, path, &base, &target.path))
                    .collect()
            });
        }
        effects.targets.push(target);
    }
    // A name bound limits what a walk hands on to the files it can name, as
    // a search filter limits a walk, so those files are read instead.
    let children: Vec<(usize, usize, bool)> = if let Some(index) = child_at {
        vec![(index, args.len(), several)]
    } else if program == "find" {
        args.iter()
            .enumerate()
            .filter(|(_, arg)| ["-exec", "-execdir", "-ok", "-okdir"].contains(&arg.as_str()))
            .map(|(index, _)| {
                let end = args[index + 1..]
                    .iter()
                    .position(|arg| arg == ";" || arg == "+")
                    .map_or(args.len(), |end| index + 1 + end);
                (
                    index + 1,
                    end,
                    args.get(end).is_some_and(|word| word == "+"),
                )
            })
            .collect()
    } else {
        Vec::new()
    };
    for (start, end, several) in children {
        // fd and find refuse to run an empty command.
        if start == end {
            continue;
        }
        let mut nested = child(command, &args[start..end], &base);
        let placed = if program == "fd" {
            if !place_names(&mut nested.argv, 1, &FD_PLACEHOLDERS, several) {
                nested.argv.extend(names(several));
            }
            true
        } else {
            place_names(&mut nested.argv, 1, &["{}"], several)
        };
        let result = infer_at(&nested, &base, host, depth + 1, &[]);
        if placed && reads_names(&nested.argv[1..], &result) {
            let exec = bounds
                .as_ref()
                .and_then(|bounds| bounds.execs.get(&(start - 1)))
                .cloned()
                .unwrap_or_default();
            let names = exec.names.as_deref();
            effects.targets.extend(handed(
                handed_roots(&paths, cwd, host, hidden, names, possible.as_slice()),
                &result.targets,
                exec.files,
            ));
        }
        effects.targets.extend(result.targets);
        effects.gaps.extend(result.gaps);
        effects.code.extend(result.code);
        effects.inline |= result.inline;
        effects.git_write |= result.git_write;
    }
}

const FD_PLACEHOLDERS: [&str; 5] = ["{}", "{/}", "{//}", "{.}", "{/.}"];

/// Puts `{}` in place of each of `markers` inside the words of `argv` from
/// `from` on, repeating each such word when a run receives `several` names,
/// so that the command's adapter sees both the first name's role and the
/// later names'. Returns whether any marker stood there.
fn place_names(argv: &mut Vec<Word>, from: usize, markers: &[&str], several: bool) -> bool {
    let mut placed = false;
    for word in argv.split_off(from) {
        if markers.iter().any(|marker| word.contains(marker)) {
            let text = markers
                .iter()
                .fold(word.text.clone(), |text, marker| text.replace(marker, "{}"));
            let word = word.with_text(text);
            if several {
                argv.push(word.clone());
            }
            argv.push(word);
            placed = true;
        } else {
            argv.push(word);
        }
    }
    placed
}

/// The words that stand for the names a run receives.
fn names(several: bool) -> Vec<Word> {
    vec![Word::literal("{}".into()); 1 + usize::from(several)]
}

/// Puts `{}` in `argv` from `from` on where `xargs` puts its items, and
/// returns whether it puts any there.
pub(super) fn place_items(argv: &mut Vec<Word>, from: usize, handoff: &Handoff) -> bool {
    let (marker, single) = match handoff {
        Handoff::Replaced(marker) => return place_names(argv, from, &[marker], false),
        Handoff::Inserted { marker, single } => (Some(marker), *single),
        Handoff::Appended { single } => (None, *single),
    };
    let at = marker
        .and_then(|marker| argv[from..].iter().position(|word| word == marker.as_str()))
        .map_or(argv.len(), |at| {
            argv.remove(from + at);
            from + at
        });
    argv.splice(at..at, names(!single));
    true
}

/// A walk can supply a read through a filter or shell code as well as a path.
/// The consumer probe uses `{}` wherever a name would go.
pub(super) fn reads_names(args: &[Word], result: &Effects) -> bool {
    result.gaps.contains(&CoverageGap::InterpreterChosenRead)
        || result.code.iter().any(|code| code.contains("{}"))
        || args
            .iter()
            .any(|word| word.role == Role::ObservedShellCode && word.contains("{}"))
        || result.targets.iter().any(|target| {
            target.effect == Effect::Read
                && (target.unresolved.contains("{}")
                    || target
                        .selection
                        .globs
                        .iter()
                        .any(|glob| glob.contains("{}")))
        })
}

/// Narrowed walks whose names a consumer reads as it reads its own operands:
/// a recursive consumer walks below each name it is handed, so the names no
/// longer bound the files it reads, unless `files` says every name is a
/// regular file.
pub(super) fn handed(mut walks: Vec<Target>, consumer: &[Target], files: bool) -> Vec<Target> {
    let walk = consumer
        .iter()
        .map(|target| target.walk)
        .max()
        .filter(|_| !files)
        .unwrap_or(Walk::None);
    for target in &mut walks {
        if walk != Walk::None {
            target.bounds = None;
        }
        target.selection.consumer = walk;
    }
    walks
}

/// The walks through which a consumer reads the names a walk prints.
pub(super) struct Printed {
    pub walks: Vec<Target>,
    /// Whether its filters bound the names, and with them the walks.
    pub bounded: bool,
    /// Whether it prints only regular files.
    pub files: bool,
}

/// What a walk hands an item consumer; `None` for a ripgrep search, which
/// prints matches of files it reads itself.
pub(super) fn printed_walks(run: &WalkRun, host: HostFacts<'_>) -> Option<Printed> {
    // The producer's own effects belong to its own command record, and its
    // argv positions mean nothing to the consumer.
    if run.program == "rg" {
        return super::search::rg_listing(&run.args, &run.cwd, host);
    }
    let Listing {
        paths,
        hidden,
        bounds,
        possible,
        ..
    } = listing_arguments(
        &run.program,
        &run.args,
        &run.cwd,
        host,
        &mut Effects::default(),
    );
    let handed = bounds.map(|bounds| bounds.printed).unwrap_or_default();
    let names = handed.names.as_deref();
    Some(Printed {
        walks: handed_roots(&paths, &run.cwd, host, hidden, names, possible.as_slice()),
        bounded: names.is_some(),
        files: handed.files,
    })
}

/// The walks through which a consumer reads the names below `roots`, which
/// `names` bound when given.
pub(super) fn handed_roots(
    roots: &[Word],
    cwd: &str,
    host: HostFacts<'_>,
    hidden: bool,
    names: Option<&[String]>,
    possible: &[String],
) -> Vec<Target> {
    let walk = if hidden { Walk::Hidden } else { Walk::Visible };
    roots
        .iter()
        .map(|root| {
            let mut target = Target::from_word(root, cwd, host, Effect::Read, walk);
            target.bounds = names.map(<[String]>::to_vec);
            if hidden {
                target.selection.names = names.unwrap_or_default().to_vec();
                target.selection.names.extend_from_slice(possible);
            }
            target
        })
        .collect()
}

/// The bound a `-path` filter puts on what find removes below `root`, as an
/// absolute pattern where possible. Find matches the filter against each path
/// as it spells it from the root word, which `root` holds joined to `base`,
/// so a filter that starts with that word matches the same paths below the
/// root's absolute path.
fn root_path_bound(bound: &str, root: &Word, base: &str, absolute: &str) -> String {
    if !bound.contains('/')
        || bound.starts_with('/')
        || root.globs
        || root.shell_matches
        || root.expands
        || root.runtime_unknown
    {
        return bound.to_owned();
    }
    let spelled = root
        .text
        .strip_prefix(&format!("{base}/"))
        .unwrap_or(&root.text);
    let rest = bound
        .strip_prefix(spelled.trim_end_matches('/'))
        .filter(|rest| rest.is_empty() || rest.starts_with('/'));
    rest.map_or_else(
        || bound.to_owned(),
        |rest| {
            format!(
                "{}{rest}",
                crate::filesystem::literal_shell_pattern(absolute)
            )
        },
    )
}

/// Where a find expression starts, after its options and paths.
fn find_expression(args: &[Word]) -> usize {
    let mut index = 0;
    let mut path = false;
    while let Some(arg) = args.get(index) {
        if arg == "-f" {
            index += 2;
            continue;
        }
        // Runtime text before the expression may be a path, so only fixed
        // text starts the expression. Options precede the paths, so after a
        // path `-delete` or `-depth` is a primary.
        if arg != "--"
            && !arg.option_unknown()
            && arg.starts_with(['-', '(', '!'])
            && (path
                || !arg
                    .strip_prefix('-')
                    .and_then(|flags| flags.chars().next())
                    .is_some_and(|flag| "HLPEXxdsO".contains(flag)))
        {
            return index;
        }
        path |= arg != "--" && (arg.option_unknown() || !arg.starts_with('-'));
        index += 1;
    }
    args.len()
}

fn listing_arguments(
    program: &str,
    args: &[Word],
    cwd: &str,
    host: HostFacts<'_>,
    effects: &mut Effects,
) -> Listing {
    if program == "find" {
        return find_arguments(args, cwd);
    }
    // fd runs everything after an exec option as the command.
    let child_at = (program == "fd")
        .then(|| {
            args.iter()
                .position(|arg| ["-x", "-X", "--exec", "--exec-batch"].contains(&arg.as_str()))
        })
        .flatten();
    let options = &args[..child_at.unwrap_or(args.len())];
    let binding = crate::options::bind(
        options,
        match program {
            "fd" => &grammars::FD,
            "du" => &grammars::DU,
            _ => &grammars::TREE,
        },
    );
    if let Some(start) = binding.unproven {
        effects.unproven.get_or_insert(start);
    }
    let mut base = cwd.to_owned();
    let mut paths = Vec::new();
    for bound in &binding.values {
        let value = bound.value.word(options);
        match bound.value.effect {
            Effect::Enter => base = at(&value, &base),
            Effect::List => paths.push(value.with_text(at(&value, &base))),
            Effect::Name => {}
            effect => {
                let mut target = Target::from_word(&value, cwd, host, effect, Walk::None);
                target.via = Via::Option;
                effects.targets.push(target);
            }
        }
    }
    let hidden = ["-H", "--hidden", "-u", "--unrestricted"]
        .iter()
        .chain(if program == "fd" {
            &[][..]
        } else {
            &["-a"][..]
        })
        .any(|flag| binding.has(flag));
    // tree --fromfile reads a listing from its operands instead of walking them.
    let fromfile = program == "tree" && (binding.has("--fromfile") || binding.has("--fromtabfile"));
    let first = binding
        .operands
        .first()
        .copied()
        .filter(|_| program == "fd");
    let pattern = first.filter(|&i| binding.unproven.is_none_or(|start| i < start));
    let expansion = first
        .filter(|&i| binding.unproven == Some(i))
        .map(|i| &options[i])
        .filter(|word| word.globs || word.shell_matches);
    let skip = usize::from(pattern.is_some() || expansion.is_some());
    for &index in &binding.operands[skip..] {
        let arg = &options[index];
        if fromfile {
            let mut target = Target::from_word(arg, cwd, host, Effect::Read, Walk::None);
            target.via = Via::Option;
            effects.targets.push(target);
        } else {
            paths.push(arg.with_text(at(arg, &base)));
        }
    }
    if paths.is_empty() && !fromfile {
        paths.push(Word::literal(base.clone()));
    }
    // When Bash expands the first operand, further matches can be roots.
    if let Some(word) = expansion {
        paths.push(word.with_text(at(word, &base)));
    }
    let glob = first.is_some() && fd_glob(&binding);
    let bounds = (program == "fd").then(|| {
        fd_bounds(
            &binding,
            options,
            pattern.filter(|_| glob).map(|i| &options[i]),
            child_at,
        )
    });
    let several = child_at.is_some_and(|index| {
        ["-X", "--exec-batch"].contains(&args[index].as_str())
            && !binding
                .values
                .iter()
                .any(|bound| bound.name == "--batch-size" && bound.value.word(options).text == "1")
    });
    Listing {
        paths,
        base,
        child_at: child_at.map(|index| index + 1),
        several,
        hidden,
        expression: args.len(),
        bounds,
        possible: expansion.filter(|_| glob).map(|word| word.text.clone()),
    }
}

fn fd_glob(binding: &crate::options::Binding) -> bool {
    binding
        .flags
        .iter()
        .rev()
        .find(|flag| ["-g", "--glob", "--regex"].contains(&flag.as_str()))
        .is_some_and(|flag| flag != "--regex")
}

/// fd hands on only names that match its glob pattern and one of its
/// extensions, so each of them bounds the names; a regex pattern does not.
fn fd_bounds(
    binding: &crate::options::Binding,
    options: &[Word],
    pattern: Option<&Word>,
    exec: Option<usize>,
) -> find::Bounds {
    let known = |word: &Word| !word.expands && !word.runtime_unknown;
    let values = |names: [&str; 2]| {
        binding
            .values
            .iter()
            .filter(move |bound| names.contains(&bound.name))
            .map(|bound| bound.value.word(options))
            .collect::<Vec<_>>()
    };
    let mut names = pattern.and_then(find::filter_names);
    let extensions = values(["-e", "--extension"]);
    if !extensions.is_empty() && extensions.iter().all(known) {
        names.get_or_insert_with(Vec::new).extend(
            extensions
                .iter()
                .map(|extension| format!("*.{}", extension.trim_start_matches('.'))),
        );
    }
    let types = values(["-t", "--type"]);
    let handed = find::Handed {
        names,
        files: !types.is_empty()
            && types
                .iter()
                .all(|kind| matches!(kind.exact(), Some("f" | "file"))),
    };
    match exec {
        // The command's output replaces the names fd would print.
        Some(index) => find::Bounds {
            execs: BTreeMap::from([(index, handed)]),
            printed: find::Handed::default(),
            deleted: None,
            reach: None,
        },
        None => find::Bounds {
            execs: BTreeMap::new(),
            printed: handed,
            deleted: None,
            reach: None,
        },
    }
}

/// The paths before a find expression and where the expression starts.
fn find_arguments(args: &[Word], cwd: &str) -> Listing {
    let expression = find_expression(args);
    let mut paths = Vec::new();
    let mut index = 0;
    while index < expression {
        let arg = &args[index];
        if arg == "-f" {
            paths.extend(args.get(index + 1).cloned());
            index += 1;
        } else if arg.option_unknown() || !arg.starts_with('-') {
            paths.push(arg.with_text(at(arg, cwd)));
        }
        index += 1;
    }
    if paths.is_empty() {
        paths.push(Word::literal(cwd.to_owned()));
    }
    Listing {
        paths,
        base: cwd.to_owned(),
        child_at: None,
        several: false,
        hidden: true,
        expression,
        bounds: find::bounds(args, expression),
        possible: None,
    }
}

/// The files the output primaries of a find expression write.
fn find_outputs(
    args: &[Word],
    expression: usize,
    cwd: &str,
    host: HostFacts<'_>,
    effects: &mut Effects,
) {
    for (index, arg) in args.iter().enumerate().skip(expression) {
        if ["-fprint", "-fprint0", "-fls", "-fprintf"].contains(&arg.as_str())
            && let Some(file) = args.get(index + 1)
        {
            let mut target = Target::from_word(file, cwd, host, Effect::Write, Walk::None);
            target.via = Via::Option;
            effects.targets.push(target);
        }
    }
}

mod find;
mod grammars;
