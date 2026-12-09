use super::{Effects, secret_name};
use crate::record::Word;

pub(super) fn infer(program: &str, args: &[Word], effects: &mut Effects) {
    let arg = |index| args.get(index).map_or("", Word::as_str);
    match program {
        "gh" => {
            // Help is a Cobra boolean, so `--help=false` can clear it.
            let help = args.iter().any(|arg| arg == "--help")
                && !args.iter().any(|arg| arg.starts_with("--help="));
            effects.token = arg(0) == "auth"
                && (arg(1) == "token" && !help || arg(1) == "status" && gh_shows_token(&args[2..]));
        }
        "glab" => {
            effects.token = arg(0) == "auth"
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
            effects.keychain = ["dump-keychain", "export"].contains(&arg(0))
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
    let words: Vec<&str> = args.iter().map(Word::as_str).collect();
    effects.stored_secret = match program {
        "gcloud" => args
            .iter()
            .any(|arg| ["print-access-token", "print-identity-token"].contains(&arg.as_str())),
        "az" => arg(0) == "account" && arg(1) == "get-access-token",
        "aws" => arg(0) == "configure" && arg(1) == "get" && secret_name(arg(2)),
        // npm masks credentials in its listings.
        "npm" => !help(args) && npmrc_prints_secret(&words, false),
        // Older pnpm releases, such as 10.x, print every setting unmasked
        // for `config list` and a `config get` without a key, and a project
        // key's raw value; the guard cannot tell which release a project
        // runs.
        "pnpm" => !help(args) && npmrc_prints_secret(&words, true),
        "kubectl" => {
            arg(0) == "config" && arg(1) == "view" && args.iter().any(|arg| arg == "--raw")
        }
        // Maskey prints the entry's value to any stdout but a terminal, and
        // only usage with a help flag.
        "mk" => arg(0) == "get" && !help(args),
        "envchain" => {
            ["--list", "-l"].contains(&arg(0))
                && args[1..]
                    .iter()
                    .any(|arg| arg == "--show-value" || arg == "-v")
        }
        "gpg" => args
            .iter()
            .any(|arg| ["--export-secret-keys", "--export-secret-subkeys"].contains(&arg.as_str())),
        _ => false,
    };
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

/// Whether an npm or pnpm command prints a registry credential from
/// `.npmrc`. `get` is both clients' shorthand for `config get`, which lists
/// every setting without a key, as `config list` does; `lists` says whether
/// those listings print credentials unmasked.
fn npmrc_prints_secret(words: &[&str], lists: bool) -> bool {
    match words {
        ["config" | "c", "list", ..] => lists,
        ["config" | "c", "get", keys @ ..] | ["get", keys @ ..] => {
            if keys.is_empty() {
                lists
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
