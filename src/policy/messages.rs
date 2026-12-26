use crate::{DenialRule, Refusal};

// Public sentences carry the safe alternatives; diagnostic effect text
// stays internal and must not replace them in consumer output.
const APPDATA: &str = "This reaches more than one file in a protected macOS app-data container, or a path in one known only at run time. Name the one file you need by its literal path, with a command that touches only that path: `cat <file>`, `grep <pattern> <file>`, the runtime's file-read tool, or `ls -ld <path>`, which also shows one directory. `ls` without `-d` and `rg` are refused even on one file, because on a directory they reach everything in it. If the path depends on a bundle ID or other computed name, get it in a separate call first. Verify it and use the literal name in the next call, as in `ls -d ~/Library/Containers/<bundle-id>`. If the fact needed takes a listing or a search, ask the user to inspect the container and share that fact.";
const BROAD: &str = "A scan rooted at the home directory or ~/Library reaches every app-data entry. Scope the scan to a project path. To find where a program, package or file is, use `command -v <name>`, `brew --prefix <formula>`, `npm root -g` or `mdfind -name <name>`, or scan one directory below the home directory, such as `~/Code` or `~/.config`.";
const FILE: &str = "This reads a credential or environment file. Do not read the file; get the one fact needed from the program that owns it. For an environment file, use `mk env` (see `mk env --help`), which prints no values: it shows which keys the file sets, where a URL in it points and what changed in it, changes one of its fields, and settles a Git conflict in it. Run a program that loads the file itself as `mk run --mask-env <file> -- <command>`. For any other file, read one non-secret setting through the client that owns the file, such as `npm config get registry` or `aws configure get region`. If a client the guard models only needs to use the file, pass it through that program's own option, such as `--env-file`, `--kubeconfig` or `ssh -i`; the guard does not control what the client does with the contents. To learn only whether the file exists, run `test -f <file>`. If none of these yields what is needed, ask the user to inspect the file and share only the fact needed.";
const STORE: &str = "This reads a directory that holds a client's credential store, such as `~/.config/gh`. List the directory with `ls` and name the subdirectories or files you need, such as `~/.config/nvim`, or restrict a search to file names that select no credential file, such as `-g '*.lua'`, `--include='*.lua'` or a Grep `glob` of `*.lua`. A broader filter such as `*.json` still selects a store file such as `auth.json`, and an exclusion such as `-g '!auth.json'` does not narrow the search. No filter narrows a search that reaches a credential directory, where files can have any name: when a search is refused although its filter selects no credential file, name the subdirectories instead. If none of these yields what is needed, ask the user to inspect the store and share only the fact needed.";
const HIDDEN_SEARCH: &str = "This recursive search walks a credential directory, where keys and tokens can have any name, so name filters do not make it safe. Search a project path outside that directory, list the directory with `ls`, or read a non-secret file in it by name, such as `~/.gnupg/gpg.conf`.";
const DUMP: &str = "This dumps environment or shell variables, including secrets, and is refused whatever filters its output. Read one variable that is not a credential with `printenv <NAME>`. List variable names without values with `awk 'BEGIN { for (name in ENVIRON) print name }'`, and filter or count that list instead.";
const PROCESS_ENVIRONMENT: &str = "This prints the environment of processes, which can hold secrets that a launcher such as `mk run` passes to the program it starts. List processes without `-E` or the dashless `e`, as in `ps aux` or `ps -axo pid,command`.";
const VARIABLE: &str = "This prints the value of a credential variable. Let the client that needs the credential read the variable itself. To check that it is set without printing it, run `[ -n \"$NAME\" ] && echo set`. If a non-sensitive fact about its value is needed, ask the user for that fact.";
pub(super) const TOKEN: &str = "This prints a Git hosting token. Use auth status without token-display flags; if authentication needs repair, ask the user to update the credential in their terminal.";
const KEYCHAIN: &str = "This extracts a password, key or other secret from the macOS Keychain. Run the client that needs it and let that client read the Keychain itself. To check that an item exists without printing its secret, look up a password with `security find-generic-password` or `find-internet-password` without `-w` or `-g`, a certificate with `security find-certificate`, or an identity with `security find-identity`.";
pub(super) const SECRET_PRINT: &str = "This prints a stored secret or access token. Run the command that uses the credential without printing it, or ask the user to run it in their own terminal and share only the non-secret fact needed.";
const TRACE: &str = "This curl call combines verbose or trace output, which can print request headers, with an input the guard treats as a credential. Drop -v and --trace; use a normal curl request for the needed result.";
const UPLOAD: &str = "This sends the contents of a credential file. Send only the required non-sensitive fields explicitly, and let the client obtain authentication from its normal credential source.";
const SSH: &str = "This reads private material in the named .ssh directory or its filesystem alias. Search public material in the project or request the exact public key or client-config path; ask the user to inspect private material locally if a specific non-sensitive fact is needed.";
const DECLARATION: &str = "Leave `agent-guard/credential-directories.json`, `agent-guard/rules.json` and their directory unchanged. If a credential directory or workflow rule needs updating, ask the user to change the declaration.";
const SSH_WRITE: &str = "This writes into the named .ssh directory or its filesystem alias, where private keys live. Write the key or certificate under a project or temporary directory instead, such as one `mktemp -d` creates, and ask the user to install it if it belongs in .ssh.";
const GREP_SSH: &str = "Grep would search private material in the named .ssh directory or its filesystem alias. Narrow the search to a project directory or an exact public key, client config, allowed_signers, or known_hosts file.";
const SESSION_KILL_BY_BLOCK_ID: &str = "A block ID names one pane, but `rex kill` ends the whole session that holds it, with every tab and pane in it, and that cannot be undone. To close only that pane, use `rex block close <block-id>`; to close one tab, use `rex window close <window-id>`. To end the whole session, run `rex kill` with the session's own ID, as in `rex kill session:<id>`. `rex whoami --json` prints the IDs of the pane, tab and session you run in.";

impl DenialRule {
    pub fn message(self) -> &'static str {
        match self {
            Self::ResourceChange => {
                "This relocates protected credential, environment or SSH content to an unprotected name. Keep both names protected, use a non-sensitive source, or ask the user to perform the change in their own terminal and share only the non-sensitive result."
            }
            Self::Declaration => DECLARATION,
            Self::BareStashRestore => {
                "All worktrees and sessions in this repository share one stash list. After a failed or empty save, a bare `git stash pop` or `git stash apply` can restore another session's entry. Use `git worktree add --detach <dir> HEAD` to test HEAD, or name your entry from `git stash list`."
            }
            Self::SplitGitWrite => {
                "Nothing ran. Claude Code may sandbox this Git write and stop it halfway on read-only files. Submit the authorized write as a separate plain git call with at most a trailing 2>&1 only if the repository, arguments, environment and input stay the same. Otherwise stop and ask for review. Check output separately."
            }
            Self::KeepGitContext => {
                "Nothing ran. Claude Code may sandbox this Git write and stop it halfway on read-only files. Keep the same repository, arguments, environment and input. Submit only the authorized operation with dangerouslyDisableSandbox: true for review. Use plain git alone only if the operation stays the same."
            }
            Self::Workflow => {
                "A local workflow rule excludes this command. Leave it unexecuted and ask the user to run it in their terminal and share only the non-sensitive result."
            }
            Self::SessionKillByBlockId => SESSION_KILL_BY_BLOCK_ID,
            Self::AppData => APPDATA,
            Self::Broad => BROAD,
            Self::File => FILE,
            Self::SearchFilter => {
                "The search filters can select a credential or environment file. The trigger shows a possible match. List names only (for ripgrep, use `rg --files` with the same roots and globs), then search the public files by name. Do not pipe the listing into a reader."
            }
            Self::Store => STORE,
            Self::HiddenSearch => HIDDEN_SEARCH,
            Self::Dump => DUMP,
            Self::ProcessEnvironment => PROCESS_ENVIRONMENT,
            Self::Variable => VARIABLE,
            Self::Token => TOKEN,
            Self::Keychain => KEYCHAIN,
            Self::StoredSecret => SECRET_PRINT,
            Self::Trace => TRACE,
            Self::Upload => UPLOAD,
            Self::Ssh => SSH,
            Self::SshWrite => SSH_WRITE,
            Self::GrepSsh => GREP_SSH,
        }
    }
}

pub(crate) fn refusal_message(cause: &Refusal) -> &'static str {
    match cause {
        Refusal::InputByteLimit => {
            "This event exceeds the input byte limit. Split the call into smaller requests, then recheck each request."
        }
        Refusal::NestingLimit => {
            "Shell nesting exceeds the supported depth of 64. Shorten the nesting or split the command, then recheck each command."
        }
        Refusal::AbsoluteCwdRequired => {
            "The event requires an absolute cwd. Use an absolute cwd, then recheck the call."
        }
        Refusal::InvalidEncoding => {
            "The event is not valid UTF-8. Encode the request as UTF-8, then recheck the call."
        }
    }
}
