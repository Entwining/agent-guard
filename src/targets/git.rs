use super::*;
use crate::options::{Grammar, Syntax};
use crate::record::Effect::{Name, Read, Write};

mod pathspec;

pub(super) fn infer_git(
    args: &[Word],
    cwd: &str,
    inputs: Inputs<'_>,
    command: &CommandRecord,
    effects: &mut Effects,
) {
    let first = effects.targets.len();
    let (index, base) = global_options(args, cwd, inputs.host, effects);
    // A configuration value set in the call can change what a subcommand
    // prints, as `log.follow` does.
    let shown = command.shown
        && !args
            .iter()
            .take(index)
            .any(|arg| arg == "-c" || arg.starts_with("--config-env"));
    // A subcommand that only names refs or settings, or reads history from
    // the object store, does not walk the directories its global options
    // select.
    if args.get(index).is_some_and(|sub| {
        names_only(sub.as_str()) || ["log", "shortlog", "show"].contains(&sub.as_str())
    }) {
        for target in &mut effects.targets[first..] {
            target.walk = Walk::None;
        }
    }
    infer_subcommand(
        args,
        index,
        &base,
        cwd,
        inputs,
        (shown, command.exact_argv()),
        effects,
    );
}

fn names_only(sub: &str) -> bool {
    "branch tag remote switch push fetch pull merge rebase cherry-pick revert reflog rev-parse describe bisect init clone submodule worktree config lfs sparse-checkout"
        .split_whitespace()
        .any(|name| name == sub)
}

fn infer_subcommand(
    args: &[Word],
    mut index: usize,
    base: &str,
    cwd: &str,
    Inputs { host, rules }: Inputs<'_>,
    (shown, exact): (bool, bool),
    effects: &mut Effects,
) {
    let Some(sub) = args.get(index) else {
        effects.check_workflow(rules, "git", &std::iter::empty());
        return;
    };
    if sub.exact().is_none() {
        effects.unproven.get_or_insert(index);
    }
    index += 1;
    // Credential fill exposes stored secrets without naming a file to read.
    effects.stored_secret |=
        sub == "credential" && args.get(index).is_some_and(|arg| arg == "fill");
    let names = names_only(sub.as_str());
    let metadata="add rm mv restore checkout reset stash check-ignore check-attr update-index ls-files status clean commit".split_whitespace().any(|name|name==sub.as_str())
        // A tree listing prints the names it selects.
        || sub == "ls-tree" && shown
        // `cat-file -s`, `-t` and `-e` print an object's size or type, or
        // only exit with whether it exists.
        || sub == "cat-file"
            && exact
            && matches!(&args[index..], [mode, _] if matches!(mode.exact(), Some("-s" | "-t" | "-e")));
    let binding = bind_subcommand(sub, &args[index..], effects);
    let history = sub == "log" && prints_history(&args[index..], &binding);
    let pathspec = !names && sub != "grep";
    let add = |path: &str, word: &Word, effect: Effect, walk: Walk, effects: &mut Effects| {
        let glob = pathspec && path.contains(['*', '?', '[']);
        let mut operand = word.with_text(crate::filesystem::normalize(path, base, ""));
        // Bash can pass an unmatched pathspec on to Git, which matches dotfiles.
        if glob && walk == Walk::Visible && !path.contains(':') {
            operand.globs = false;
            operand.shell_matches &= history;
        }
        let mut target = Target::from_word(&operand, cwd, host, effect, walk);
        target.glob = glob;
        effects.targets.push(target);
        if effect == Effect::Read
            && let Some((_, path)) = path.split_once(':')
        {
            let mut target = Target::from_word(
                &word.with_text(crate::filesystem::normalize(path, base, "")),
                cwd,
                host,
                effect,
                Walk::None,
            );
            target.glob = glob;
            effects.targets.push(target);
        }
    };
    let operands = std::iter::once(sub).chain(binding.operands.iter().map(|&i| &args[index + i]));
    effects.check_workflow(rules, "git", &operands);
    for bound in &binding.values {
        let value = bound.value.word(&args[index..]);
        match bound.value.effect {
            Effect::Name => {}
            Effect::Read if bound.name == "-L" => {
                infer_line_range(&value, base, cwd, host, effects)
            }
            Effect::Read => add(&value.text, &value, Effect::Read, Walk::None, effects),
            effect => {
                effects
                    .targets
                    .push(Target::from_word(&value, base, host, effect, Walk::None))
            }
        }
    }
    if let Some(start) = binding.unproven {
        effects.unproven.get_or_insert(index + start);
    }
    // Patterns given as option values leave every operand a pathspec.
    let mut pattern = sub != "grep"
        || binding
            .values
            .iter()
            .any(|bound| ["-e", "-f"].contains(&bound.name));
    let mut bundle_action = None;
    let mut bundle_output = false;
    for operand in binding.operands {
        let arg = &args[index + operand];
        // After a word the grammar cannot place, no operand becomes the grep
        // pattern.
        pattern |= binding.unproven.is_some_and(|start| start <= operand);
        // A bundle action is data; only create's first file is an output.
        if sub == "bundle" && bundle_action.is_none() {
            bundle_action = Some(arg.text.clone());
            continue;
        }
        if !pattern {
            pattern = true;
            continue;
        }
        let output =
            sub == "bundle" && bundle_action.as_deref() == Some("create") && !bundle_output;
        bundle_output |= output;
        let (effect, walk) = if output {
            (Effect::Write, Walk::None)
        } else if metadata || history && shown {
            // A directory pathspec selects every file below it.
            (Effect::Meta, Walk::Visible)
        } else if names {
            (Effect::Name, Walk::None)
        } else {
            (Effect::Read, Walk::Visible)
        };
        match pathspec::parse(arg) {
            // An exclusion only removes paths from the selected set.
            Some(magic) if magic.exclude => {}
            Some(magic) => add(magic.path, arg, effect, walk, effects),
            None => add(arg, arg, effect, walk, effects),
        }
    }
}

fn bind_subcommand(sub: &Word, args: &[Word], effects: &mut Effects) -> crate::options::Binding {
    let name = sub.exact();
    let stash = if name == Some("stash") {
        args.first().and_then(Word::exact)
    } else {
        None
    };
    let binding = if matches!(stash, Some("pop" | "apply")) {
        // Conflict labels on apply take values. Only a second operand after
        // the action names a stash entry.
        const RESTORE: Grammar = Grammar {
            short: "h",
            flags: "--help",
            ..Grammar::partial(
                Syntax::Getopt,
                &[("--label-ours --label-theirs --label-base", Name)],
            )
        };
        let binding = crate::options::bind(args, &RESTORE);
        effects.bare_stash_restore |=
            binding.operands == [0] && !binding.has("-h") && !binding.has("--help");
        binding
    } else {
        crate::options::bind(args, subcommand_options(sub.as_str()))
    };
    effects.git_write |= match name {
        Some("stash") => !matches!(stash, Some("list" | "show")),
        Some("rebase") => !binding.has("--show-current-patch"),
        Some(
            "switch" | "checkout" | "merge" | "pull" | "reset" | "cherry-pick" | "revert" | "am"
            | "restore" | "push",
        ) => true,
        _ => false,
    };
    binding
}

/// The `git log` options that print commit metadata and nothing derived from
/// what the files a commit changes contain, or which files they are:
/// `--stat` counts changed lines, and `--follow`, `--name-only` and
/// `--diff-filter` print or select by the files themselves.
const HISTORY: &str = "--format --pretty --oneline --date --abbrev-commit --no-abbrev-commit --decorate --no-decorate --graph --all --reverse --first-parent --no-merges --merges --date-order --topo-order --color --no-color -n --max-count --skip --since --after --until --before --author --committer --grep";

/// Whether every word of a `git log` is a revision, a pathspec or one of the history
/// options, each spelled whole: a grouped word such as `-pn5` could add an
/// option that prints file contents.
fn prints_history(words: &[Word], binding: &crate::options::Binding) -> bool {
    let listed = |name: &str| HISTORY.split_whitespace().any(|listed| listed == name);
    let count = |digits: &str| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
    words.iter().enumerate().all(|(at, word)| {
        binding.operands.contains(&at)
            || binding
                .values
                .iter()
                .any(|bound| bound.value.index == at && bound.value.prefix == 0)
            || word.exact().is_some_and(|text| {
                text == "--"
                        || listed(text)
                        || text
                            .split_once('=')
                            .is_some_and(|(name, _)| name.starts_with("--") && listed(name))
                        // `-<number>` and `-n<number>` limit how many commits
                        // it lists.
                        || text
                            .strip_prefix("-n")
                            .or_else(|| text.strip_prefix('-'))
                            .is_some_and(count)
            })
    })
}

/// `-L` names its file after a line range or `:funcname`, and the range, a
/// regex in it and the file name may each contain a colon, so the text after
/// any colon may be the file. Without a literal colon the shell supplies the
/// range, so the whole value may be.
fn infer_line_range(
    value: &Word,
    base: &str,
    cwd: &str,
    host: HostFacts<'_>,
    effects: &mut Effects,
) {
    let mut files: Vec<&str> = value
        .text
        .match_indices(':')
        .map(|(colon, _)| &value.text[colon + 1..])
        .collect();
    if files.is_empty() {
        files.push(&value.text);
    }
    for file in files {
        effects.targets.push(Target::from_word(
            &value.with_text(crate::filesystem::normalize(file, base, "")),
            cwd,
            host,
            Effect::Read,
            Walk::None,
        ));
    }
}

fn global_options(
    args: &[Word],
    cwd: &str,
    host: HostFacts<'_>,
    effects: &mut Effects,
) -> (usize, String) {
    let mut index = 0;
    let mut base = cwd.to_owned();
    while let Some(arg) = args.get(index).filter(|arg| arg.starts_with('-')) {
        effects.git_context |= arg.starts_with("-C")
            || arg.starts_with("-c")
            || matches!(arg.as_str(), "--git-dir" | "--work-tree")
            || arg.starts_with("--git-dir=")
            || arg.starts_with("--work-tree=");
        if effects.unproven.is_none() && arg.option_unknown() {
            effects.unproven = Some(index);
        }
        let takes = effects.unproven.is_none()
            && [
                "-C",
                "-c",
                "--git-dir",
                "--work-tree",
                "--namespace",
                "--exec-path",
            ]
            .contains(&arg.as_str());
        let path = arg
            .strip_prefix("--work-tree=")
            .map(|text| arg.with_text(text.to_owned()))
            .or_else(|| {
                if takes && ["-C", "--work-tree"].contains(&arg.as_str()) {
                    args.get(index + 1).cloned()
                } else {
                    None
                }
            });
        if let Some(path) = path {
            base = crate::filesystem::normalize(&path, &base, "");
            effects.targets.push(Target::from_word(
                &path.with_text(base.clone()),
                cwd,
                host,
                Effect::Enter,
                Walk::Visible,
            ));
        }
        // Repository-directory values retain the read role at the command cwd,
        // independently of the work-tree base used for pathspecs.
        let directory = arg
            .strip_prefix("--git-dir=")
            .map(|text| arg.with_text(text.to_owned()))
            .or_else(|| {
                (takes && arg == "--git-dir")
                    .then(|| args.get(index + 1).cloned())
                    .flatten()
            });
        if let Some(directory) = directory {
            effects.targets.push(Target::from_word(
                &directory,
                cwd,
                host,
                Effect::Read,
                Walk::Visible,
            ));
        }
        if takes
            && arg == "-c"
            && let Some(value) = args.get(index + 1)
        {
            // Configuration values retain the generic operand's read role.
            effects.targets.push(Target::from_word(
                value,
                cwd,
                host,
                Effect::Read,
                Walk::Visible,
            ));
        }
        index += if takes { 2 } else { 1 };
    }
    (index, base)
}

/// The value options of a subcommand whose values are not data, and of those
/// whose data values agents pass in separate words. Git's parse-options binds
/// `-xVALUE`, `-x VALUE`, `--name=VALUE` and `--name VALUE`; other options
/// keep the operand roles.
fn subcommand_options(sub: &str) -> &'static Grammar {
    match sub {
        "rebase" => {
            &const {
                Grammar {
                    flags: "--show-current-patch",
                    ..Grammar::partial(Syntax::Getopt, &[])
                }
            }
        }
        "config" => &const { Grammar::partial(Syntax::Getopt, &[("-f --file --blob", Read)]) },
        "blame" => &const { Grammar::partial(Syntax::Getopt, &[("--contents", Read)]) },
        "commit" => {
            &const {
                Grammar::partial(
                    Syntax::Getopt,
                    &[
                        ("-F --file --pathspec-from-file -t --template", Read),
                        ("-m --message", Name),
                    ],
                )
            }
        }
        "tag" | "merge" => {
            &const {
                Grammar::partial(
                    Syntax::Getopt,
                    &[("-F --file", Read), ("-m --message", Name)],
                )
            }
        }
        "add" | "rm" | "restore" | "reset" | "checkout" | "stash" => {
            &const { Grammar::partial(Syntax::Getopt, &[("--pathspec-from-file", Read)]) }
        }
        "grep" => {
            &const {
                Grammar::partial(
                    Syntax::Getopt,
                    &[
                        ("-f", Read),
                        (
                            "-e -A --after-context -B --before-context -C --context --max-depth -m --max-count --threads",
                            Name,
                        ),
                    ],
                )
            }
        }
        "diff" | "log" | "show" | "whatchanged" | "diff-tree" | "diff-index" | "diff-files"
        | "range-diff" => {
            // Every short option of git-log, git-diff and git-show that takes a
            // separate value is listed: in a group such as `-IS .env`, `-I`
            // takes `S`, and an unlisted `-I` would leave `.env` to `-S`.
            // Options that take only a glued value (`-B`, `-C`, `-M`, `-U`,
            // `-X`) are left out: read as a group of letters, no value Git
            // accepts for them ends in one that takes the next word.
            &const {
                Grammar::partial(
                    Syntax::Getopt,
                    &[
                        ("--output", Write),
                        ("-L -O", Read),
                        (
                            "-S -G -I -l -n --find-object --diff-filter --grep --grep-reflog --author --committer --max-count --skip --since --after --until --before --date",
                            Name,
                        ),
                    ],
                )
            }
        }
        "archive" => {
            &const {
                Grammar::partial(
                    Syntax::Getopt,
                    &[
                        ("-o --output", Write),
                        ("--add-file", Read),
                        ("--prefix --format --remote --exec", Name),
                    ],
                )
            }
        }
        "format-patch" => {
            &const {
                Grammar::partial(
                    Syntax::Getopt,
                    &[
                        ("-o --output-directory --output", Write),
                        ("--signature-file", Read),
                    ],
                )
            }
        }
        _ => &const { Grammar::partial(Syntax::Getopt, &[]) },
    }
}
