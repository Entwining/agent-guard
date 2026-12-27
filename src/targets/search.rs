use super::*;

pub(super) fn infer_search(
    program: &str,
    args: &[Word],
    command: &CommandRecord,
    cwd: &str,
    host: HostFacts<'_>,
    effects: &mut Effects,
) {
    let (mut operands, filters, hidden, names, recursive) =
        search_arguments(program, args, cwd, host, effects);
    let unrestricted = program == "grep" || hidden;
    let pathless = operands.is_empty()
        && !(program == "rg" && searches_input(command))
        && (program != "grep" || hidden);
    let items = pathless && xargs_appends(command);
    let implicit = pathless && !items;
    if pathless {
        operands.push(Word::literal(cwd.to_owned()));
    }
    let hidden_walk = recursive || matches!(program, "rg" | "ag") && hidden;
    let walk = if hidden_walk && !names {
        Walk::Hidden
    } else if program != "grep" || hidden {
        Walk::Visible
    } else {
        Walk::None
    };
    let bounds = (walk != Walk::None && !names)
        .then(|| filters.bounds())
        .flatten();
    let enters_hidden = filters.enters_hidden();
    let directories: std::rc::Rc<[String]> = if unrestricted || names {
        Default::default()
    } else {
        filters.directories().collect()
    };
    let globs: std::rc::Rc<[String]> = filters.selecting().map(str::to_owned).collect();
    for root in operands {
        let mut target = Target::from_word(
            &root,
            cwd,
            host,
            if names { Effect::List } else { Effect::Read },
            walk,
        );
        target.search = implicit && !args.iter().any(|arg| arg == "--help" || arg == "-h");
        if items {
            target.via = Via::Items;
        }
        // ripgrep and ag skip hidden names unless `--hidden` makes the walk
        // hidden or a positive glob matches the name. Bounds decide which
        // names a glob enters; without them, a glob such as `*` enters any.
        target.walk_hidden = walk == Walk::Hidden
            || !matches!(program, "rg" | "ag")
            || bounds.is_none() && enters_hidden;
        if !names {
            target.selection.globs = globs.clone();
            target.selection.directories = directories.clone();
            target.selection.hidden = unrestricted || enters_hidden;
            if walk == Walk::Hidden {
                target.selection.names = bounds.clone().unwrap_or_default();
            }
        }
        target.bounds.clone_from(&bounds);
        effects.targets.push(target);
    }
}

pub(super) fn rg_listing(
    args: &[Word],
    cwd: &str,
    host: HostFacts<'_>,
) -> Option<listing::Printed> {
    let (mut roots, filters, hidden, names, _) =
        search_arguments("rg", args, cwd, host, &mut Effects::default());
    if !names {
        return None;
    }
    if roots.is_empty() {
        roots.push(Word::literal(cwd.to_owned()));
    }
    let hidden = hidden || filters.enters_hidden();
    let bounds = filters.bounds();
    let possible = if bounds.is_none() {
        filters.selecting().map(str::to_owned).collect()
    } else {
        Vec::new()
    };
    Some(listing::Printed {
        walks: listing::handed_roots(&roots, cwd, host, hidden, bounds.as_deref(), &possible),
        bounded: bounds.is_some(),
        files: false,
    })
}

#[derive(Default)]
struct Filters {
    positive: Vec<Word>,
    unknown: bool,
}

impl Filters {
    fn add(&mut self, glob: Word, uncertain: bool) {
        if glob.known_prefix().starts_with('!') {
            return;
        }
        self.unknown |= uncertain || glob.expands || glob.runtime_unknown;
        self.positive.push(glob);
    }

    // grep can match '..' against an operand, but a relative descendant
    // selected below a root never contains that component.
    fn bounds(&self) -> Option<Vec<String>> {
        if self.unknown {
            return None;
        }
        crate::filesystem::filter_bounds(self.positive.iter().map(Word::as_str))
    }

    fn selecting(&self) -> impl Iterator<Item = &str> {
        self.positive
            .iter()
            .map(Word::as_str)
            .filter(|glob| !glob.split('/').any(|part| part == ".."))
    }

    fn hidden(&self) -> impl Iterator<Item = (&str, &str)> {
        self.selecting()
            .map(|glob| glob.rsplit_once('/').unwrap_or(("**", glob)))
            .filter(|(_, last)| last.starts_with(['.', '*', '?', '[', '{']))
    }

    fn enters_hidden(&self) -> bool {
        self.unknown || self.hidden().next().is_some()
    }

    // One glob can enter a hidden directory and another select its files.
    // Spell the leading dot explicitly so '?aws' reaches '.aws'.
    fn directories(&self) -> impl Iterator<Item = String> {
        self.hidden().map(|(parent, last)| {
            if let Some(rest) = last.strip_prefix('?') {
                format!("{parent}/.{rest}")
            } else if last.starts_with('*') {
                format!("{parent}/.*{}", last.trim_start_matches('*'))
            } else {
                format!("{parent}/{last}")
            }
        })
    }
}

/// Whether ripgrep without a path searches standard input, which it does when
/// a pipe or a here-document feeds it; `/dev/null` is a device, so it searches
/// the directory.
fn searches_input(command: &CommandRecord) -> bool {
    matches!(
        command.stdin,
        crate::record::Stdin::Stream | crate::record::Stdin::Data(_)
    ) && !command.redirects.iter().any(|redirect| {
        redirect.fd == 0 && redirect.direction == Direction::In && redirect.target == "/dev/null"
    })
}

/// Whether `xargs` appends its items as the search's operands. macOS `xargs`
/// does not run the utility on empty input, so such a search walks the items
/// rather than its working directory; under `-I` or `-J` the items go only
/// where the marker stands.
fn xargs_appends(command: &CommandRecord) -> bool {
    matches!(
        command.handoff,
        Some(crate::record::Handoff::Appended { .. })
    )
}

fn search_arguments(
    program: &str,
    args: &[Word],
    cwd: &str,
    host: HostFacts<'_>,
    effects: &mut Effects,
) -> (Vec<Word>, Filters, bool, bool, bool) {
    let mut operands = Vec::new();
    let mut filters = Filters::default();
    let mut explicit = false;
    let mut names = false;
    let mut visibility = Visibility::default();
    let mut options = true;
    let mut position = 0;
    let mut fixed = false;
    let mut patterns = Vec::new();
    // Whether the first operand is a word whose runtime text could spell an
    // option: it is then the pattern or an option, never a file.
    let mut unproven_pattern = false;
    while position < args.len() {
        let arg = &args[position];
        if options && effects.unproven.is_none() && arg.exact() == Some("--") {
            options = false;
            position += 1;
            continue;
        }
        let short = (options && arg.starts_with('-') && !arg.starts_with("--") && arg.len() > 1)
            .then(|| short_flags(program, arg, visibility, &mut names, effects));
        let glued_glob = matches!(short, Some((Some((at, 'g')), ..)) if glued_pattern(arg, at));
        if options && effects.unproven.is_none() && arg.option_unknown() && !glued_glob {
            effects.unproven = Some(position);
            // A file listing takes no pattern, and the word may spell a
            // search mode that makes every operand, earlier ones too, a file
            // the search reads.
            unproven_pattern = !names && operands.is_empty() && !arg.starts_with('-');
            names = false;
        }
        // From a word whose runtime text could spell an option that consumes
        // the next word or re-roles the operands, including the pattern
        // before it, no option consumes a word and only what widens the
        // search applies; even a later `--` may be such an option's value.
        let scan = effects.unproven.is_some();
        let mut value_option = None;
        if options && arg.starts_with("--") {
            let (key, value) = long_value(arg);
            if key == "include" && program == "rg" {
                effects.include_advice = true;
            }
            let mut next = visibility;
            long_visibility(program, key, &mut next);
            if scan {
                visibility.hidden |= next.hidden;
                visibility.recursive |= next.recursive;
            } else {
                fixed |= key == "fixed-strings";
                names = key == "files" || names && !SEARCH_MODES.contains(&key);
                visibility = next;
            }
            if (if program=="rg" {"regexp file glob iglob type type-not encoding replace color colors sort sortr max-depth max-filesize pre pre-glob engine threads max-columns type-add type-clear path-separator context-separator field-context-separator field-match-separator after-context before-context context max-count ignore-file dfa-size-limit regex-size-limit hyperlink-format hostname-bin generate in in0 max-bytes glob-not"} else {"regexp file include exclude exclude-dir exclude-from label context after-context before-context max-count binary-files devices directories"}).split_whitespace().any(|option|option==key)
            {
                value_option = Some((key.to_owned(), value));
            }
        } else if let Some((value, literal, next)) = short {
            value_option = value.map(|(offset, ch)| short_value(program, arg, offset, ch));
            fixed |= literal && !scan;
            visibility = next;
        } else {
            operands.push(arg.clone());
        }
        if let Some((key, inline)) = value_option {
            let filter = matches!(key.as_str(), "g" | "glob" | "iglob" | "include");
            let value = inline.or_else(|| {
                // An uncertain filter can add reads. Its value is still
                // a possible operand, so inspect it again on the next step.
                let next = args.get(position + 1);
                position += usize::from(!scan);
                next.filter(|_| !scan || filter).cloned()
            });
            if let Some(value) = value {
                match key.as_str() {
                    "d" | "directories" if program == "grep" && value == "recurse" => {
                        visibility.hidden = true;
                        visibility.recursive = true;
                    }
                    "e" | "regexp" if !scan => {
                        explicit = true;
                        patterns.push(value.text);
                    }
                    "f" | "file" | "ignore-file" | "exclude-from" => {
                        explicit |= !scan && matches!(key.as_str(), "f" | "file");
                        effects.targets.push(Target::from_word(
                            &value,
                            cwd,
                            host,
                            Effect::Read,
                            Walk::None,
                        ));
                    }
                    _ if filter => filters.add(value, scan || glued_glob),
                    _ => {}
                }
            }
        }
        position += 1;
    }
    if !explicit
        && !names
        && (effects.unproven.is_none() || unproven_pattern)
        && !operands.is_empty()
    {
        patterns.push(operands.remove(0).text);
    }
    effects.independent_arguments = independent_operands(args, &operands);
    effects.bre_advice = bre_advice(program, fixed, &patterns);
    let Visibility {
        hidden, recursive, ..
    } = visibility;
    (operands, filters, hidden, names, recursive)
}

/// The long options that select a ripgrep search output mode, as `-c` and
/// `-l` do. The last output mode wins, so a search mode after `--files`
/// searches the files that `--files` would list.
const SEARCH_MODES: [&str; 5] = [
    "files-with-matches",
    "files-without-match",
    "count",
    "count-matches",
    "json",
];

/// Whether the search enters hidden names and directories, as its options
/// so far select.
#[derive(Clone, Copy, Default)]
struct Visibility {
    hidden: bool,
    no_hidden: bool,
    unrestricted: usize,
    recursive: bool,
}

fn long_visibility(program: &str, key: &str, visibility: &mut Visibility) {
    match key {
        "hidden" => {
            visibility.hidden = true;
            visibility.no_hidden = false;
        }
        "no-hidden" => {
            visibility.hidden = false;
            visibility.no_hidden = true;
        }
        "unrestricted" => {
            visibility.unrestricted += 1;
            visibility.hidden |=
                (program == "ag" || visibility.unrestricted >= 2) && !visibility.no_hidden;
        }
        "recursive" => {
            visibility.recursive = program == "grep";
            visibility.hidden |= visibility.recursive;
        }
        _ => {}
    }
}

fn long_value(arg: &Word) -> (&str, Option<Word>) {
    // Preserve fixed bytes such as the `!` of an excluding glob.
    arg[2..]
        .split_once('=')
        .map_or((&arg[2..], None), |(k, v)| {
            (k, Some(arg.suffix(arg.len() - v.len())))
        })
}

// Every match of -g*.env supplies a value. A match of -g* can instead
// be bare -g and consume the following word.
fn glued_pattern(arg: &Word, at: usize) -> bool {
    let fixed = arg.known_prefix().len();
    (arg.globs || arg.shell_matches)
        && at < fixed
        && (at + 1 < fixed
            || !arg.expands
                && !arg.runtime_unknown
                && !crate::filesystem::expands_to(arg, &arg[..=at]))
}

fn short_value(program: &str, arg: &Word, offset: usize, ch: char) -> (String, Option<Word>) {
    let tail = &arg[offset + ch.len_utf8()..];
    (
        ch.to_string(),
        if tail.is_empty() {
            None
        } else {
            let value = if program == "rg" {
                tail.strip_prefix('=').unwrap_or(tail)
            } else {
                tail
            };
            Some(arg.suffix(arg.len() - value.len()))
        },
    )
}

fn bre_advice(program: &str, fixed: bool, patterns: &[String]) -> bool {
    // Regex advice applies to patterns, never to path operands or fixed strings.
    program == "rg"
        && !fixed
        && patterns.iter().any(|pattern| {
            pattern
                .as_bytes()
                .windows(2)
                .enumerate()
                .any(|(index, bytes)| {
                    bytes == b"\\|" && (index == 0 || pattern.as_bytes()[index - 1] != b'\\')
                })
        })
}

fn short_flags(
    program: &str,
    arg: &Word,
    mut visibility: Visibility,
    names: &mut bool,
    effects: &mut Effects,
) -> (Option<(usize, char)>, bool, Visibility) {
    let mut fixed = false;
    for (offset, ch) in arg.char_indices().skip(1) {
        if program == "rg" {
            fixed |= ch == 'F';
            *names &= !matches!(ch, 'c' | 'l');
            if ch == 'u' {
                visibility.unrestricted += 1;
                visibility.hidden |= visibility.unrestricted >= 2 && !visibility.no_hidden;
            }
            if ch == '.' {
                visibility.hidden = true;
            }
            if ch == 'r' {
                effects.replace_advice = true;
            }
        } else if program == "grep" && (ch == 'r' || ch == 'R') || program == "ag" && ch == 'u' {
            visibility.hidden = true;
            visibility.recursive |= program == "grep";
        }
        if (if program == "rg" {
            "efgGtTEABCmMjrd"
        } else {
            "efABCmdD"
        })
        .contains(ch)
        {
            return (Some((offset, ch)), fixed, visibility);
        }
    }
    (None, fixed, visibility)
}
