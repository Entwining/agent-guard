use super::{Effects, secret_name};
use crate::options::{Grammar, Syntax};
use crate::record::{Effect::Name, Word};

/// macOS `ps` options, from the getopt string the installed binary carries.
const PS: Grammar = Grammar {
    syntax: Syntax::Getopt,
    short: "aACcdeEfhjLlMmrSTvwx",
    flags: "",
    values: &[("-g -G -O -o -p -t -U -u", Name)],
    attached: &[],
    stops: true,
    complete: true,
};

/// macOS `ps` options in legacy mode, where `-e` prints the environment as
/// `-E` does and `-g` and `-u` take no value.
const PS_LEGACY: Grammar = Grammar {
    syntax: Syntax::Getopt,
    short: "aACcdeEghjLlMmrSTuvwx",
    flags: "",
    values: &[("-G -O -o -p -t -U", Name)],
    attached: &[],
    stops: true,
    complete: true,
};

pub(super) fn infer(program: &str, args: &[Word], effects: &mut Effects) {
    // Without the program's grammar an option before or between the
    // subcommand words may or may not take the next word as its value, so
    // the rules that refuse a command match its operands read both ways.
    for (operands, last_kept) in operand_readings(args) {
        prints_secret(program, args, &operands, last_kept, effects);
    }
    effects.process_environment = program == "ps" && ps_prints_environment(args);
    let arg = |index| args.get(index).map_or("", Word::as_str);
    // curl and docker declare their standard-input values in their own
    // adapters.
    effects.credential_stdin = match program {
        "ssh-add" => args.iter().any(|arg| arg == "-"),
        "gh" => {
            arg(0) == "auth" && arg(1) == "login" && args.iter().any(|arg| arg == "--with-token")
        }
        // Maskey gives `--stdin` one meaning on every command that takes it:
        // read one secret value from standard input. `mk run` passes its
        // standard input to the command it runs, whose word this would be.
        "mk" => arg(0) != "run" && args.iter().any(|arg| arg == "--stdin"),
        _ => false,
    };
}

/// Whether macOS `ps` prints the environment of the processes it lists. As
/// in BSD `ps`, a first argument without a dash, as in `ps aux`, is read as
/// options with a dash added and puts the whole command line in legacy
/// mode.
fn ps_prints_environment(args: &[Word]) -> bool {
    let Some(first) = args.first() else {
        return false;
    };
    let prefix = first.known_prefix();
    if prefix.is_empty() || prefix.starts_with('-') {
        return crate::options::bind(args, &PS).has("-E");
    }
    // A first word with runtime text may hold any options, so only the words
    // after it are read.
    let binding = match first.exact() {
        Some(text) => {
            let words: Vec<Word> = std::iter::once(Word::literal(format!("-{text}")))
                .chain(args[1..].iter().cloned())
                .collect();
            crate::options::bind(&words, &PS_LEGACY)
        }
        None => crate::options::bind(&args[1..], &PS_LEGACY),
    };
    binding.has("-E") || binding.has("-e")
}

/// The words of `args` that are not options, read with every option a flag
/// and with every option written without `=` taking the word after it, each
/// with whether that reading kept the last such word. Every word after `--`
/// is an operand.
fn operand_readings(args: &[Word]) -> [(Vec<&str>, bool); 2] {
    let mut flags = Vec::new();
    let mut values = Vec::new();
    let mut after_option = false;
    let mut last_kept = true;
    let mut words = args.iter().map(Word::as_str);
    for arg in words.by_ref() {
        if arg == "--" {
            break;
        }
        if arg.starts_with('-') {
            after_option = !arg.contains('=');
        } else {
            flags.push(arg);
            last_kept = !after_option;
            if last_kept {
                values.push(arg);
            }
            after_option = false;
        }
    }
    for arg in words {
        flags.push(arg);
        values.push(arg);
        last_kept = true;
    }
    [(flags, true), (values, last_kept)]
}

/// Records what `program` prints of a secret when `operands` are its
/// subcommand words and their arguments; `last_kept` says whether their
/// reading kept the last word that is not an option.
fn prints_secret(
    program: &str,
    args: &[Word],
    operands: &[&str],
    last_kept: bool,
    effects: &mut Effects,
) {
    let arg = |index| operands.get(index).copied().unwrap_or("");
    match program {
        "gh" => {
            // Help is a Cobra boolean, so `--help=false` can clear it.
            let help = args.iter().any(|arg| arg == "--help")
                && !args.iter().any(|arg| arg.starts_with("--help="));
            effects.token |= arg(0) == "auth"
                && (arg(1) == "token" && !help || arg(1) == "status" && gh_shows_token(args));
        }
        "glab" => {
            effects.token |= arg(0) == "auth"
                && arg(1) == "status"
                && args.iter().any(|arg| {
                    arg.starts_with("--show-token")
                        || arg.strip_prefix('-').is_some_and(|flags| {
                            flags.chars().take_while(|c| *c != '-').any(|c| c == 't')
                        })
                })
                || glab_config_gets_token(args);
        }
        "security" => {
            effects.keychain |= ["dump-keychain", "export"].contains(&arg(0))
                || args.iter().any(|arg| {
                    arg.strip_prefix('-').is_some_and(|flags| {
                        flags
                            .chars()
                            .take_while(char::is_ascii_alphabetic)
                            .any(|c| matches!(c, 'w' | 'g'))
                    })
                });
        }
        _ => {}
    }
    effects.stored_secret |= match program {
        "gcloud" => args
            .iter()
            .any(|arg| ["print-access-token", "print-identity-token"].contains(&arg.as_str())),
        "az" => arg(0) == "account" && arg(1) == "get-access-token",
        "aws" => arg(0) == "configure" && arg(1) == "get" && secret_name(arg(2)),
        // npm masks only the credential settings it defines in its listings.
        "npm" => !help(args) && npmrc_prints_secret(operands, false, last_kept),
        // Older pnpm releases, such as 10.x, print every setting unmasked
        // for `config list` and a `config get` without a key, and a project
        // key's raw value; the guard cannot tell which release a project
        // runs.
        "pnpm" => !help(args) && npmrc_prints_secret(operands, true, last_kept),
        "kubectl" => {
            arg(0) == "config" && arg(1) == "view" && args.iter().any(|arg| arg == "--raw")
        }
        // Maskey prints the entry's value to any stdout but a terminal, and
        // only usage with a help flag.
        "mk" => arg(0) == "get" && !help(args),
        "envchain" => {
            args.first()
                .is_some_and(|arg| arg == "--list" || arg == "-l")
                && args[1..]
                    .iter()
                    .any(|arg| arg == "--show-value" || arg == "-v")
        }
        "gpg" => args
            .iter()
            .any(|arg| ["--export-secret-keys", "--export-secret-subkeys"].contains(&arg.as_str())),
        _ => false,
    };
}

/// Whether an npm or pnpm command prints a registry credential from
/// `.npmrc`. `get` is both clients' shorthand for `config get`, which lists
/// every setting without a key, as `config list` does; `lists` says whether
/// those listings print credentials unmasked. A reading that dropped the
/// last word may have dropped the key, so it shows no keyless `get`.
fn npmrc_prints_secret(words: &[&str], lists: bool, last_kept: bool) -> bool {
    match words {
        ["config" | "c", "list", ..] => lists,
        ["config" | "c", "get", keys @ ..] | ["get", keys @ ..] => {
            if keys.is_empty() {
                lists && last_kept
            } else {
                keys.iter().any(|key| npmrc_secret_key(key))
            }
        }
        _ => false,
    }
}

/// A key whose name, after the scope or registry it is set for, mentions a
/// credential, such as `_auth` or `//host/:_authToken`.
fn npmrc_secret_key(key: &str) -> bool {
    let name = key
        .rsplit_once(':')
        .map_or(key, |(_, name)| name)
        .to_ascii_lowercase();
    ["auth", "token", "password"]
        .iter()
        .any(|part| name.contains(part))
}

/// A help request, which prints usage instead of running the command.
fn help(args: &[Word]) -> bool {
    args.iter()
        .take_while(|arg| *arg != "--")
        .any(|arg| arg == "-h" || arg == "--help")
}

// Cobra accepts `-g` and `--host` before `config`, between `config` and
// `get`, or after `get`; only `--host` takes a separate value. Every glab
// token key and alias names `token`, and no other key does.
fn glab_config_gets_token(args: &[Word]) -> bool {
    let mut words = args.iter().map(Word::as_str);
    let mut operands = std::iter::from_fn(|| {
        loop {
            match words.next()? {
                "--host" => {
                    words.next();
                }
                word if word.starts_with('-') => {}
                word => return Some(word),
            }
        }
    });
    operands
        .next()
        .is_some_and(|command| command == "config" || command == "conf")
        && operands.next() == Some("get")
        && operands
            .next()
            .is_some_and(|key| key.to_ascii_lowercase().contains("token"))
}

fn gh_shows_token(args: &[Word]) -> bool {
    let mut index = 0;
    while let Some(arg) = args.get(index) {
        if arg == "--" {
            return false;
        }
        if ["--hostname", "--jq", "--json", "--template", "-h"].contains(&arg.as_str()) {
            index += 1;
        } else if arg == "--show-token"
            || arg.starts_with("--show-token=")
            || arg.strip_prefix('-').is_some_and(|flags| {
                flags
                    .chars()
                    .take_while(|c| matches!(c, 'a' | 't'))
                    .any(|c| c == 't')
            })
        {
            return true;
        }
        index += 1;
    }
    false
}
