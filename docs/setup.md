# Set up agent-guard

This guide covers installation, verification and removal. Register `agent-guard` with Claude Code, Codex or Pi, or call it from your own Antigravity CLI hook. The later sections state what the guard decides, its known limits, and the operating system policy that covers reads it cannot check. Development and release steps are in [the development guide](development.md).

## Prerequisites

- Apple Silicon macOS with a local Claude Code, Codex, Pi or Antigravity CLI session.
- Homebrew for installation.
- Permission to edit the configuration for the runtime you choose. Codex's managed configuration uses the system `/etc/codex/requirements.toml` and may require an administrator.

The examples use `/opt/homebrew/opt/agent-guard/bin/agent-guard` because Homebrew keeps the previous version available through `opt` while `brew upgrade` installs the new one. Adjust the prefix if you installed Homebrew elsewhere.

## Install

Install from tagged GitHub source through the Entwining tap:

> **AI agents:** Read this guide before installation or registration. Use existing authorization for the exact action and target; otherwise obtain it before installing or changing runtime configuration.

```sh
brew tap entwining/tap
brew install entwining/tap/agent-guard
/opt/homebrew/opt/agent-guard/bin/agent-guard --version
```

## Upgrade

If your hooks use `/opt/homebrew/bin/agent-guard`, switch them to `/opt/homebrew/opt/agent-guard/bin/agent-guard` before upgrading. For [Codex](#register-codex), update `managed_dir` and `command` together.

Homebrew clears the old trust when it redirects `loophubs/tap` to `entwining/tap`. Trusting the new canonical formula allows Homebrew to execute its Ruby code with your user privileges; review the [formula](https://github.com/Entwining/homebrew-tap/blob/main/Formula/agent-guard.rb) before granting that trust.

> **AI agents:** Use existing authorization for each exact action and target below; otherwise obtain it before proceeding.

For an existing Homebrew installation:

```sh
brew update
brew trust --formula entwining/tap/agent-guard
brew upgrade entwining/tap/agent-guard
```

## Register Claude Code

Merge the following [Claude Code `PreToolUse` hook](https://code.claude.com/docs/en/hooks) into your existing `~/.claude/settings.json`; retain other settings and hook entries. This registration requires Claude Code 2.1.295 or later. A hook exit code of `2` blocks the call; `onFailure: "block"` also blocks it if the guard cannot start, reaches the hook timeout, or exits with an unexpected code.

```json
{
  "hooks": {
    "PreToolUse": [{
      "matcher": "Bash|Read|Edit|Write|Grep",
      "hooks": [{ "type": "command", "command": "/opt/homebrew/opt/agent-guard/bin/agent-guard --runtime claude", "timeout": 5, "onFailure": "block" }]
    }]
  }
}
```

Start a new Claude Code session after saving. This matcher covers the named shell, file, and search tools; another tool needs its own matching handler if it should be checked.

### Avoid partial Git writes in Claude Code

If you exclude plain `git` from Claude Code's sandbox, a pipe or a preceding `cd` can put the whole call back in the sandbox. A checkout can then stop halfway at a read-only file. Add `--claude-sandbox-git` to the Claude Code hook command above to refuse these calls before they run. Install a version that supports this flag first. Earlier versions block unknown options. Leave the flag off for other runtimes.

The check covers `switch`, `checkout`, `rebase`, `merge`, `pull`, `reset`, `cherry-pick`, `revert`, `am`, `restore`, `push` and `stash`, except `stash list`, `stash show` and `rebase --show-current-patch`. Submit plain Git commands alone or in a list joined by newlines, `;`, `&&` or `||`. Only `LANG`, `TERM` and `NODE_ENV` assignments and a trailing `2>&1` are exempt. Check output in a separate call instead of piping a write to `tail`.

Keep the repository, arguments, environment and input of the authorized operation. When a wrapper, an assignment, `cd`, `-C`, `-c`, `--git-dir`, `--work-tree` or a patch fed to `git am` matters, request review of the operation with `dangerouslyDisableSandbox: true`. This skips only this check. The guard neither grants permission nor determines whether the runtime actually enables its sandbox. Unrecognized commands and syntax retain the usual coverage limits.

The check follows writes in the calling shell, including code piped to `bash -s`. It skips commands that Rex starts in a separate terminal and text piped to a named script such as `bash check.sh`. The other guard checks still apply. Submit a local write separately from a Rex launch.

## Register Codex

Use a [managed `PreToolUse` hook](https://learn.chatgpt.com/docs/hooks) in macOS's [system requirements file](https://learn.chatgpt.com/docs/enterprise/managed-configuration), `/etc/codex/requirements.toml`. Merge these tables with existing requirements rather than replacing the file. This registration requires Codex 0.173.0 or later. A hook exit code of `2` blocks the call; `onFailure = "block"` also blocks it if the guard cannot start, reaches the hook timeout, or exits with an unexpected code.

```toml
[features]
hooks = true

[hooks]
managed_dir = "/opt/homebrew/opt/agent-guard/bin"

[[hooks.PreToolUse]]
matcher = "^Bash$"

[[hooks.PreToolUse.hooks]]
type = "command"
command = "/opt/homebrew/opt/agent-guard/bin/agent-guard --runtime codex"
timeout = 5
onFailure = "block"
```

Start a new Codex session and inspect `/hooks` to confirm this `PreToolUse` hook appears as managed. This registration and the verified Codex integration cover Bash calls only. Before adding another matcher, verify that the runtime's tool name and event payload match a supported guard input.

## Register Pi

Create the [Pi `tool_call` extension](https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/extensions.md) below at `~/.pi/agent/extensions/agent-guard.ts`, then start or reload Pi so it discovers the extension. Returning `block: true` prevents the call.

```ts
import { spawnSync } from "node:child_process";
import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";

const guard = "/opt/homebrew/opt/agent-guard/bin/agent-guard";

export default function (pi: ExtensionAPI) {
  pi.on("tool_call", (event, ctx) => {
    if (!["bash", "read", "edit", "write", "grep"].includes(event.toolName)) return;
    const input = event.input as Record<string, unknown>;
    const toolInput = event.toolName === "bash" ? input : { ...input, file_path: input.path };
    const result = spawnSync(guard, ["--runtime", "pi"], {
      cwd: ctx.cwd,
      input: JSON.stringify({ tool_name: event.toolName, tool_input: toolInput, cwd: ctx.cwd }),
      encoding: "utf8",
      timeout: 4500,
    });
    if (result.status === 0) return;
    const failure = result.error?.message ?? (result.signal ? `signal ${result.signal}` : `exit ${result.status}`);
    return {
      block: true,
      reason:
        result.stderr?.trim() ||
        `[error:agent-guard/guard_unavailable] The agent guard did not complete its check (${failure}), so this call is blocked. If a call that reads a single public file is blocked too, run agent-guard --version and report this message to the user, with the version if that command ran.`,
    };
  });
}
```

A failed, missing, or timed-out guard check blocks the Pi tool call. When the guard gives no reason, for example because it could not start, the extension's own reason carries the `guard_unavailable` marker described under [Reason markers](#reason-markers).

## Call from an Antigravity CLI hook

In Antigravity CLI 1.6.1, match `^(run_command|read_file|write_file|edit_file)$` in a `PreToolUse` hook. Pass the event's absolute `cwd`, `toolCall.name` and only the following `toolCall.args` fields to `agent-guard --runtime agy` as JSON on stdin. File contents count toward the [256 KiB input limit](#how-the-guard-decides).

| Tool | Arguments |
| --- | --- |
| `run_command` | `CommandLine` and, if present, the absolute `Cwd` that overrides `cwd` |
| `read_file`, `write_file`, `edit_file` | `Path`, relative to `cwd` or absolute |

Antigravity ignores user and workspace hook failures, so registering the binary directly would let blocked calls proceed. When the guard exits `0`, print `{}` to leave the decision to Antigravity. For any other outcome, including failure to start, a signal or a timeout, print `{"decision":"deny","reason":"…"}`. Use the guard's standard error as the reason when available. Exit the hook successfully in both cases. Stop waiting for the guard after its 2.8-second deadline but before the hook itself times out.

## Declare credential directories

The guard knows where common clients keep credentials. To protect another client's credential directory, such as a CLI that keeps its sign-in session under `~/.config`, list it in `credential-directories.json` in agent-guard's configuration directory: `$XDG_CONFIG_HOME/agent-guard` when the hook's environment sets an absolute `XDG_CONFIG_HOME`, otherwise `~/.config/agent-guard`.

```json
["~/.config/example-cli", "~/.local/share/other-cli/sessions"]
```

The file is a JSON array of directories below HOME or outside it, each written from HOME with a leading `~/` or as an absolute path. Every file below a listed directory is treated as a credential, as the guard treats the keys in GnuPG's `private-keys-v1.d`: reading, searching or copying them is refused, and so is a walk of a directory that holds a listed directory, whatever file-name filters it uses, while listing the directory and reading file metadata (`ls`, `stat`, `wc -c`) remain permitted. Listing a directory below `~/.config` therefore refuses every recursive search of `~/.config` itself; an agent then searches the subdirectories it names. The protection also holds where symbolic links lead the directories above a listed directory. The declaration only adds protection: a call the guard refuses without it stays refused. Without the file, the guard protects only its built-in locations. A file that is not such an array, or a link to a file that is missing, blocks every call with `declaration_fault` until it is repaired or removed. Each check reads the file, so a change applies to the next call.

An agent may read the declaration but not create or change it: creating, writing or editing the file, including an in-place edit, is refused with `declaration_change` even before the file exists, because a malformed file blocks every call; moving or removing the file or a directory above it is refused while it lists a directory, because that would silently drop the protection. A `find -delete` inside agent-guard's configuration directory is then refused, and one whose starting point holds that directory is refused unless its name filters, or path filters written from that starting point, exclude the declaration; a path filter that ends in a file pattern the declaration's name also matches, such as `*.json`, does not exclude it. Where symbolic links lead the directory or the file, as when dotfiles manage them, the same holds at the location they lead to. Maintain the file yourself, for example from your dotfiles. This write protection covers the commands and tools the guard models, as its read protection does. Keep agent-guard's configuration directory and the file, every link that leads to them and the locations those links lead to out of the paths the runtime's sandbox lets agents write, so that code an interpreter runs cannot change or replace the file, and a replaced link cannot lead the next check to another file.

## Workflow rules

To refuse a command across runtimes, put a JSON array in `rules.json` beside the [credential directory declaration](#declare-credential-directories). These rules refuse `git push` when any operand starts with `production` (including a remote or branch name) and refuse a bare `deploy`:

```json
[
  {"command":["git","push"],"when":{"prefix":"production"}},
  {"command":["deploy"],"when":"no_operand"}
]
```

Each `command` starts with a program name without a path, followed by zero or more literal words. The guard compares those words in order. Omit `when` or set it to `"always"` to refuse every match. Use `"no_operand"` to require no remaining words or `{"prefix":"…"}` to match any remaining word with that known start. For Git subcommands and Rex session operations the guard uses operands after binding recognized options and their values. For other programs and launchers it uses the arguments as written, including options. A rule can match a supported wrapper or the program it runs. It cannot infer what an alias, an unknown argument or a script will do.

Use at most 128 rules. Words and prefixes must be nonempty and contain no control characters. Run `agent-guard --check-rules < candidate.json` before replacing the file yourself. Exit 0 means the syntax is valid. A malformed or unreadable file blocks calls with `rules_fault` until you restore or remove it. The same write restrictions apply as for the credential directory declaration. Rules can only add refusals. The built-in Git stash and Rex rules work even without a file.

## Decision records

To measure coverage with a shell hook, create a private local log and give the hook an append descriptor. For example, in a Claude Code hook script:

```sh
umask 077
exec agent-guard --record --runtime claude 3>>"$HOME/guard-decisions.jsonl"
```

Keep `--record` first. The guard appends one JSON line per completed check to regular file descriptor 3. Each line contains `runtime`, `decision` (`allow`, `advice`, `deny`, `refuse` or `error`), `reason` (an ID or null), `gaps` (distinct coverage gap categories) and `elapsed_us` (microseconds). An `allow` with gaps means the guard could only check part of the call. The record omits commands, paths, argument values, tool names and session identifiers. The runtime still receives its usual output.

Recording is off by default and best effort. A missing descriptor, a write error, a crash or an entry deadline can leave a gap in the log. Rotate the file yourself. Keep it outside agent-writable paths.

## Verify

Check the installed version and an allowed synthetic event:

```sh
/opt/homebrew/opt/agent-guard/bin/agent-guard --version
printf '%s\n' '{"tool_name":"Bash","tool_input":{"command":"ls"}}' | /opt/homebrew/opt/agent-guard/bin/agent-guard --runtime codex
```

The event is checked, not executed. Require exit code `0` and no output for this event. This smoke check does not show that a runtime loaded its hook. Inspect the runtime's hook listing and confirm registration separately.

## Remove

First remove the entry you added from Claude Code's `PreToolUse` list, Codex's `/etc/codex/requirements.toml`, Pi's `~/.pi/agent/extensions/agent-guard.ts`, or your Antigravity hook. Keep unrelated entries and requirements. Restart or reload the runtime and verify that its hook listing no longer contains the guard. For Codex, retain any existing `[features].hooks` setting needed by other hooks.

Then uninstall:

```sh
brew uninstall entwining/tap/agent-guard
```

## Example decisions

The guard runs as a pre-tool hook. A blocked call never starts. The agent receives the reason and a safe alternative:

```text
$ rg -n TODO ~
[policy:agent-guard/broad_scan] DENIED: A scan rooted at the home directory or ~/Library reaches every app-data entry. Scope the scan to a project path. To find where a program, package or file is, use `command -v <name>`, `brew --prefix <formula>`, `npm root -g` or `mdfind -name <name>`, or scan one directory below the home directory, such as `~/Code` or `~/.config`. If work remains undone, tell the user what and why. Triggered by `/Users/alex`.

$ cat .env
[policy:agent-guard/credential_file] DENIED: This reads a credential or environment file. Query its client for one non-secret setting (`npm config get registry` or `aws configure get region`). Use `test -f <file>` for existence, `ssh -i` for SSH authentication and `mk env list <file>` for env keys without values. Wrap commands that load env files with `mk run --mask-env <file> -- <command>`. Run independent checks separately. If necessary, ask the user to inspect the file and share only the non-secret fact. If work remains undone, tell the user what and why. Triggered by `/Users/alex/project/.env`.
```

`rg -n TODO src` inside a project passes without output. Each block's [reason marker](#reason-markers) names its class and condition so session logs can attribute it without matching the wording.

The guard names an alternative only when it refuses a call, so each session learns it from its first refused call. To spare that call, add the rule to the instructions your runtimes load in every session, such as `AGENTS.md` or `CLAUDE.md`:

```text
Do not read credential or environment files, dump the environment, or list other apps' data under ~/Library. Get the one fact needed from the program that owns a file: `mk env` for an environment file, a single-setting query such as `npm config get registry` for a client's file, and `test -f <file>` for whether it exists. Read one variable that is not a credential with `printenv <NAME>`. Inside another app's container, name one path literally with `cat`, `grep` or `ls -ld`. To search a client's directory such as `~/.codex` or `~/.config`, list it with `ls` and name the subdirectories or files you need.
```

### Keeping a search complete

Read a project's public `.cargo/config.toml` for Cargo settings. Use `mk env list` for keys in the current directory's `.env` and `.env.*` files without values. To reproduce a test order failure, run the tests together and separately.

When you need every reference, keep the full search scope. A search limited to `*.ts` can miss the only match in a `.tsx` file. List names with the tool that interprets the pattern.

- In `rg jobs .cargo/*.toml`, the shell can select both `config.toml` and `credentials.toml`. Run `ls -d -- .cargo/*.toml` in the same shell and directory. For each matched directory the search would enter, list its files too.
- In `rg -g '*.*' TODO docs`, ripgrep selects the files. Use `rg --files -g '*.*' docs` with the same traversal options. Dropping the glob can lose hidden names and add extensionless files, even when the count stays the same.

Verify which files are public, then search every relevant one by name. Never pipe the list into a reader. If any files remain unchecked, say which ones and why. Limit claims about missing matches to the files you checked.

A direct credential read takes priority over `shell_pattern` and `search_filter`. In `grep -rn TODO certs/*.pem .env`, the guard reports `hidden_search` first because the wildcard can name directories and `grep -r` includes hidden files. The entire call stays blocked. Run independent checks separately.

## How the guard decides

The guard denies a call when it recognizes a protected target together with an operation that exposes it, such as a read, a listing, a walk or a relocation, or when a command prints a secret. A program the guard does not know, shell syntax it does not model and a target it cannot resolve do not deny the call: the guard checks the rest of the command and leaves those parts to [operating system read restrictions](#operating-system-read-restrictions). A check that fails, receives a malformed event or runs out of time blocks the call, because it did not finish. Exit code `0` means the guard found no objection; it does not override the runtime's own permission rules.

The guard protects the top entry of a repository's shared Git stash list from an implicit restore. It refuses `git stash pop` and `git stash apply` without an entry, even with `--index` or `-q` or after a save in the same call. A failed save or one with nothing to save leaves the previous entry on top. Restoring it can bring another session's changes into this worktree, and a successful `pop` also drops that entry. To test HEAD, use `git worktree add --detach <dir> HEAD`. To restore your own changes, identify the entry with `git stash list` and name it explicitly, as in `git stash apply 'stash@{1}'`.

The guard refuses `rex kill` and `rex session kill` when an argument is a block ID, such as `block:<id>`. A block is one pane, but Rex resolves the ID to the session that holds it and ends that session with every tab and pane in it, without undo. To close one pane, use `rex block close <block-id>`; to close one tab, use `rex window close <window-id>`. Ending a whole session stays permitted by its ID, ID suffix or label, as in `rex kill session:<id>`. When a call also reaches protected material, the refusal names that instead.

A `rg` or `find` scan started from `~` enters other apps' containers under `~/Library`. macOS records each crossing as App Data access (`SystemPolicyAppDataDetailed`). This can trigger repeated permission prompts. Broad reads can also bring `.env` files, private keys or the whole environment into the agent's context.

A command may read, write, change or inspect one named file in another app's container, which triggers at most one permission prompt for that app. Listings, walks and wildcards inside a container, and a path in one that the shell computes at run time, are refused because each can reach many entries. The guard also refuses credential and environment file reads and commands that dump environment variables or print a secret. Named non-sensitive files remain permitted.

`ps` is refused when it prints the environment of the processes it lists, which can hold secrets that a launcher such as `mk run` passes to the program it starts. The guard reads `ps` options as macOS `ps` does: `-E` anywhere among them, as in `ps -axE` or `/bin/ps -E -p 123`, and, when the first argument has no leading dash, as in `ps auxe` or `ps ax -e`, also `e`, because macOS `ps` then reads the whole command line in legacy mode, where `e` means `-E`. A keyword list such as `-o pid,command` holds no options, and no keyword prints the environment, so `ps aux`, `ps -eo pid,args` and `ps -axo pid,command` are permitted.

Scans of broad filesystem roots are denied: an unscoped `rg`, `fd`, `ag`, `ack`, or `tree` run from the home directory is refused; pass an explicit project path. A lone help or version option, as in `rg --help`, `rg -V`, `fd --version` or `tree --help`, makes `rg`, `fd`, `ag` or `tree` print and exit without searching, so it is permitted anywhere; with any other argument, or when `xargs` may replace its words, the call is checked as a search. `ack` also reads options from `ACK_OPTIONS` and `.ackrc`, so `ack --version` is checked as a search, as is `tree -h`, which prints sizes. `rg` without a path searches the pipe or here-document that feeds it, as ripgrep does, so `git log | rg fix` scans no directory. A search that `xargs` runs without `-I` or `-J` walks the names `xargs` appends rather than its working directory, because macOS `xargs` does not run it on empty input, so `cd ~ && find .claude -type f -name '*.jsonl' | xargs rg foo` is checked as a walk of the names `find` prints. A recursive search of a project is permitted, including one that enters hidden files, such as `grep -r`, `rg --hidden` or `find . -type f -exec cat {} +`. When name filters bound the files a walk reads, the guard compares them with credential and environment file names at any depth: `grep -r --include`, `rg -g`, `fd -g` or `-e`, and a `find` whose `-name` or `-path` test runs before its `-exec` action or before the names it prints into `xargs` read only files whose names end in the literal text after each filter's last wildcard, such as `*.ts` or `Makefile`. Such a walk is refused when a filter names a credential or environment file, as `--include='*.pem'`, `-name '.env*'` and `find . -name auth.json.bak -exec cat {} +` do. A filter that only shares a suffix with such a name does not name it, so `--include='*.json'` and `-g '*.json*'` are permitted although `auth.json` ends in `.json`. A walk rooted at a credential directory, such as `find ~/.gnupg -name '*.ts' -exec cat {} +` or `rg --files ~/.aws | xargs cat`, and a consumer that walks a credential directory it is handed, as in `find . -name .gnupg | xargs rg foo`, are refused whatever their filters, because keys and tokens there can have any name. Such a walk that hands its names to code, such as `sh -c` or `python3 -c` with the name inside the code or passed as an argument, is refused whatever the code does; run a metadata command directly instead, as in `find ~/.aws -type f -exec stat {} +`. Where several names reach one run, as `xargs` without `-I`, `find -exec ... {} +` and `fd -X` hand them, a command such as `grep` reads the names after the first as input files even when it takes the first as its pattern, so `find ~/.aws -type f | xargs grep -F` is refused while `find ~/.aws -type f | xargs -I{} grep -F {} README.md` is permitted. A named public file, including a resolved link to one, does not traverse hidden files and remains permitted with recursive flags. The guard checks lexical protection and resolves links before using file metadata to distinguish that file from a directory; metadata failures remain failed checks.

A listing whose output names only what it examined is checked as that examination, not as a walk or a read, when its output reaches only the agent: the tool result, `/dev/null`, or a pipe through programs that only display or count text, which are `cat`, `head`, `tail`, `cut`, `tr`, `sort`, `grep`, `sed` running one `s` command, and `wc`, each with options the guard reads both where macOS stops reading options, at the first operand, and where GNU builds read them after it. Such listings are `find` with `-maxdepth 0`, which examines its paths, or `-maxdepth 1`, which lists them as `ls` does; `git log` whose options print only commit metadata, such as `--format`, `--oneline`, `--date` and `-n`, so that its pathspecs only select which commits it lists; and `git ls-tree`. So `find ~ -maxdepth 1 -name '.*' | sort | head` and `git log --oneline -- .env | cat` are permitted, while the same commands are checked as a walk or a read when their names go on to a file, a command substitution, `xargs`, a `read` loop or another program, which can turn them into reads; a count from `wc` may go anywhere. A listing that a wrapper such as `xargs`, `script` or `rex run` runs, also inside shell code the wrapper runs as in `xargs -I{} sh -c 'git log {}'`, or whose arguments the shell splits at run time, is checked as a walk or a read wherever its output goes, because its words or its output are not the ones the call spells; a display or count program that such a wrapper runs is not one of the readers above. An `-exec`, `-ok`, `-delete` or `-fprint` action and a depth the shell sets at run time leave a `find` unbounded, and `-empty` reads one more level. `--name-only`, `--follow`, `--diff-filter`, `--stat` and `-p` make `git log` print or select by the files themselves, and a `-c` or `--config-env` setting in the call can do the same. `git cat-file -s` and `-t` print only an object's size or type and `-e` only exits with whether it exists, so they are permitted wherever their output goes when the call spells them directly, outside any code whose words `xargs` replaces.

Private `.ssh` material is protected at any location, including aliases of the home SSH directory. Reading or searching the whole directory is refused because that scope includes private material; listing it and reading file metadata are permitted. Exact public files (`config`, `config.*`, `*.pub`, `allowed_signers`, `known_hosts*`) remain permitted. For the home SSH directory and its aliases, a directory with one of those names is still a private search scope.

Moving or hard-linking a protected file to an unprotected name is refused: the relocation check applies to `mv` and hard `ln` when the source is protected and the destination name is unprotected. Removal, renames between protected names, symbolic-link creation and copy-destination writes retain their original roles. The guard refuses creating, writing or replacing the [credential directory declaration](#declare-credential-directories) or [workflow rules](#workflow-rules). While either file adds protection, it also refuses moving or removing either file or their directory. Moving a credential store directory is permitted only onto the location of another store whose credential files include its own, such as `mv ~/.config/glab-cli ~/Library/Application\ Support/glab-cli`; `mv` into an existing directory is checked at the name the store lands on, and `mv ~/.codex ~/backup/codex` is refused. Copy sources are still reads, so copying protected contents is denied. SSH write protection covers copy destinations and redirections into a private `.ssh` scope; moving or hard-linking a file onto such a name keeps the rename role and is permitted. Metadata maintenance (`chmod`, `chown`, `touch`, `stat`) and size or digest reads (`wc`, `file`, `shasum`, `md5`, `cksum`) remain permitted on credential paths because their output does not disclose file contents; App Data protection and existing SSH write protection apply independently. This distinction does not widen the guard's existing content-editing or client-use roles.

Policy and coverage refusals name what to do instead and ask the agent to tell you what it skipped and why if any work remains undone. A policy denial ends with the path, command or argument that triggered it, as in ``Triggered by `~/.aws/credentials`.`` Deadline and resource-limit errors ask for smaller calls with explicit public targets. A malformed event or another checker fault names steps the agent can take itself: run `agent-guard --version` and one call that reads a single public file, and report the message to the user, with the version if `agent-guard --version` ran, only if that call is blocked too. After a malformed event, the agent also reports when the same call is blocked again, because the guard then needs an update for the runtime's hook event. After another fault, the agent splits the call into calls naming explicit public targets, reports a call naming a single target that is still blocked, with that target, and continues with work that does not need it. None of these steps authorizes the blocked operation.

The serialized event is limited to 262,144 bytes, and shell substitutions/groups to 64 simultaneous nested delimiters. Excess input or nesting, a relative working directory, and invalid UTF-8 are refused with a reason that asks the caller to shorten or split the request, supply an absolute working directory, or encode UTF-8. Malformed events, filesystem probe faults and other operational errors remain failed checks; the hook blocks both kinds with exit status `2`. The entry deadline is 2.8 seconds, below the example consumer timeout of 5 seconds; a check still running then is blocked with `checker_incomplete`. A guard that crashes before it answers exits without a verdict, and the registrations above block that call: Claude Code and Codex through `onFailure`, and the Pi extension for any status other than `0`.

## Reason markers

Every blocking reason produced by the guard or the documented Pi extension starts with a marker that names who blocked the call and why, so a session log or index can attribute the decision without matching its wording:

```text
[policy:agent-guard/app_data] DENIED: This reads a protected macOS app-data directory. …
```

Hook failures blocked by Claude Code's or Codex's `onFailure` setting use that runtime's own diagnostic, outside the guard's marker contract.

The marker is `[<class>:agent-guard/<id>]`, followed by one space and the reason. For Claude Code, a reason the checker gives after reading the event keeps its `DENIED:` prefix after the marker; every other reason, such as a usage or entry failure, follows the marker directly. The class is the disposition:

- `policy`: the call reaches protected material, or violates a built-in or local workflow rule. The reason names a safe alternative.
- `coverage`: the event exceeds the guard's size or nesting limit, or lacks an absolute working directory or valid UTF-8; splitting or correcting the call makes it checkable.
- `error`: the check itself failed or ran out of time; the call is blocked without a verdict.

The ID names the checked condition. A condition that can block in more than one class keeps one ID, so a class and ID pair identifies a reason. An ID stays the same when only the wording changes; a materially different condition or recovery receives a new ID, and a retired ID is never reused. Advice that does not block a call carries no marker.

| ID | Class | Condition |
| --- | --- | --- |
| `resource_change` | policy | Moving or hard-linking protected content to an unprotected name |
| `declaration_change` | policy | Creating, writing, moving or removing the [credential directory declaration](#declare-credential-directories) or [workflow rules](#workflow-rules) |
| `bare_stash_restore` | policy | Running `git stash pop` or `git stash apply` without naming an entry |
| `split_git_write` | policy | A Git write combined with other commands or shell syntax under `--claude-sandbox-git` |
| `keep_git_context` | policy | A Git write whose directory, arguments or environment may require review under `--claude-sandbox-git` |
| `workflow` | policy | A user-declared workflow rule matched the command |
| `session_kill_by_block_id` | policy | Giving `rex kill` or `rex session kill` a block ID, which ends the whole session that holds the block |
| `app_data` | policy | Reading a protected macOS app-data directory |
| `broad_scan` | policy | A scan rooted at the home directory or `~/Library` |
| `credential_file` | policy | Reading a credential or environment file |
| `shell_pattern` | policy | A shell path pattern can match a credential or environment file |
| `search_filter` | policy | A search filter can select a credential or environment file |
| `credential_store` | policy | Reading a directory that holds a client's credential store |
| `hidden_search` | policy | A recursive read that can reach credentials through a directory or wildcard |
| `variable_dump` | policy | Dumping environment or shell variables |
| `process_environment` | policy | `ps` printing the environment of processes |
| `credential_variable` | policy | Printing a credential variable, other than into a client's standard input |
| `git_hosting_token` | policy | Printing a Git hosting token |
| `keychain` | policy | Extracting a password from the macOS Keychain |
| `stored_secret` | policy | Printing a stored secret or access token |
| `curl_trace` | policy | curl verbose or trace output that can print request headers |
| `credential_upload` | policy | Sending a credential file's contents |
| `ssh_private` | policy | Reading private material in an `.ssh` directory or its alias |
| `ssh_private_write` | policy | Writing into an `.ssh` directory or its alias |
| `grep_ssh_private` | policy | A Grep tool search over private `.ssh` material |
| `input_byte_limit` | coverage | The event exceeds the input byte limit |
| `nesting_limit` | coverage | Shell nesting exceeds 64 levels |
| `absolute_cwd_required` | coverage | The event has no absolute working directory |
| `invalid_encoding` | coverage | The event is not valid UTF-8 |
| `malformed_input` | error | An event that is not a complete JSON event with the documented tool fields |
| `probe_fault` | error | A filesystem metadata check failed |
| `guard_fault` | error | An internal checker fault |
| `rules_fault` | error | The workflow rules file is unreadable or invalid |
| `declaration_fault` | error | The [credential directory declaration](#declare-credential-directories) exists but is not a readable JSON array of directories |
| `deadline` | error | The check did not finish before its deadline |
| `usage` | error | The hook command line is not a supported invocation |
| `relative_home` | error | `HOME` is not an absolute path |
| `checker_incomplete` | error | The checker ended without a verdict or was still running at the entry deadline |
| `reason_missing` | error | The checker blocked the call without a reason |
| `guard_unavailable` | error | The [Pi extension](#register-pi) received no reason from the guard |

## Known limits

The guard is a bounded preflight check: it decides from the targets it infers under modelled command semantics. Operating system read restrictions must cover the reads these limits leave out. The examples describe limits; they are not instructions to access real protected material.

### Calls that reach the guard

A disabled, skipped, or unregistered hook cannot inspect a call. The documented Claude Code and Codex registrations and Pi extension block guard launch failures and timeouts; a registration without that failure policy, or a runtime release older than it requires, lets the call proceed unchecked. Custom tools and processes outside the registered runtime are not checked, and neither Claude Code's `Glob`, even from `~`, nor Pi's `find` and `ls` tools are covered by the example matchers or the guard's input handlers. Whether Codex runs the hook for an `exec_command` call made from its code mode is unverified.

Tool paths are checked as the consumer resolves them: Claude Code reads a Grep `file_path` as its `path` when `path` is absent and trims surrounding whitespace, and Pi replaces Unicode spaces and drops a leading `@`. A Claude Code Write with only `path` is refused as malformed input. A `file:` spelling in a Claude Code or Pi tool path is checked as a relative name; Pi itself decodes a lowercase `file://` URL into the path it names, so such a Pi tool path is not checked as that path. [Codex's hook input omits the `workdir` an `exec_command` call runs in](https://github.com/openai/codex/issues/33986), so relative paths in Codex Bash calls are checked against the session `cwd`.

The Antigravity CLI matcher covers only `run_command`, `read_file`, `write_file` and `edit_file`. Separate search and directory listing tools are outside its scope. The guard checks commands under both bash and zsh. It expands a leading `~`, strips `file://` and leaves `..` to the kernel. Antigravity's shell selection and path resolution are unverified.

### What a command does when it runs

- The stash check does not consult Git or verify ownership. An explicit entry, including `0` or `stash@{0}`, can still refer to another session's changes. Positions can change between listing and restoring entries. The guard does not expand Git aliases.
- The Rex check reads the command, not Rex's state. A variable the call does not assign is unknown, so `rex kill "$REX_BLOCK"`, which ends the caller's own session, is permitted, and so is a block ID that a command substitution prints. A block ID the call itself assigns to a variable is refused like a literal one. A kill that `find -exec` or `fd -x` runs directly, or that goes through `rex api` or `rex do`, is not checked.
- The guard does not know what a program outside its program table does with the paths it is handed, so `aws s3 cp .env s3://bucket/x`, `open .env`, `chezmoi cat ~/.aws/credentials` and `python3 script.py .env` are permitted, as is an interpreter script's argument. Ruby's and Perl's line-loop options `-n` and `-p` are recognized after the script name as well, so `ruby script.rb -n .env` is refused as a read of `.env`. The value of an option that a known program's grammar does not define is still read as a path, as in `cat --include .env input.txt`. A file the client uses itself, such as `ssh -i`, `docker run --env-file` or `uv run --env-file`, is allowed by design; the guard does not control what the client, or a command it runs with the loaded values, does with its contents, beyond denying the commands on the dump-command list.
- To list environment variable names, use `awk 'BEGIN { for (name in ENVIRON) print name }'`. The guard refuses `env | cut -d= -f1` because a value can span lines and expose its continuation.
- A credential variable is one whose name contains `TOKEN`, `SECRET`, `KEY`, `PASSWORD` or `CREDENTIAL` in any case and has an uppercase letter, as environment names such as `API_TOKEN` and `TF_VAR_db_password` do; `printenv` reads only the environment, so every such name it is given counts. A name without an uppercase letter, such as a loop's `key` or `token_id`, is read as the script's own variable, so a value copied into one, as in `token="$API_TOKEN"; echo "$token"`, is printed without a refusal. An indirect expansion such as `ref=API_TOKEN; echo "${!ref}"` is not read as the credential it names. Printing only a credential's length or whether it is set passes when the expansion stands on its own (`${#API_TOKEN}`, `${API_TOKEN:+set}`), not inside another expansion's word. Output of `echo`, `printf` or `printenv` passes when every redirection of its standard output writes to `/dev/null` and no pipe follows, as in `printenv API_TOKEN >/dev/null`; zsh writes to each redirection and to the pipe, and to the terminal after an input redirection such as `1</dev/null`, so `>&2 >/dev/null`, `>/dev/null | cat` and `1</dev/null` keep the refusal.
- A command that prints a credential variable is refused unless `echo`, `printf` or `printenv` writes it, as in `printf '%s\n' "$DEPLOY_KEY"`, and its standard output is piped straight into a client that reads its standard input as a credential: `ssh-add -`, curl sending standard input as a header, data, a form field or an upload (`-H @-`, `-d @-`, `--json @-`, `-F 'name=<-'`, `-T -`), `gh auth login --with-token`, `docker login --password-stdin` or a Maskey command given `--stdin`, such as `mk set --stdin`. Every alternative of that next stage must be such a client, so another program before the client, a compound command or function, `xargs`, `script`, a variable that may name another program, and curl reading standard input for anything else as well (`-K -`, `--variable name@-`, `-w @-`, `--url @-`, `-b -`) keep the refusal, as do zsh's `print`, a here-string reader and a producer whose standard output is redirected. The guard trusts the rest of such a pipe: shell tracing (`set -x`, `bash -x`) prints the producer's arguments, `/usr/bin/printf` takes the value as an argument, a process substitution `> >(…)` takes the producer's output without counting as a redirection, a program or option word the shell fills from a default such as `"${PROG:-ssh-add}"` is read as that default, and curl's `--libcurl`, `-w '%{url_effective}'` and a `file:` upload reproduce the request locally. A here-string is not a pipe: it is refused only for a reader such as `cat`, so `ssh-add - <<<"$DEPLOY_KEY"` passes, and so does `grep . <<<"$DEPLOY_KEY"`, which prints it.
- Launchers that run another command (`uv run`, `uv tool run`, `uvx`, `npm exec`, `npm x`, `npx`, `pnpm exec`, `pnpm dlx`, `bunx`, `bun x`, `op run`, `dotenv`, Maskey's `mk run`, and Rex's `rex run`, `rex split`, `rex new` and `rex window new`) are read from their documented options. The operands of `mk run` before its `--` name the Maskey entries it loads, not files, and those of `rex new` and `rex window new` name the session or window. Rex starts the command after `--` in a new terminal, so the shell's pipe and redirections do not reach it and a credential it prints is refused; without a command, Rex opens a shell in its `-c` directory without reading it, and text that `rex send` or a paste event types into a terminal is input to the program running there, which the guard does not check. A file the launcher loads itself, and a package source, index or interpreter it may take from a local path, is used rather than read. The inner command is checked as its own program, and a script that `uv run` runs with Python (after `--script`, or a name ending in `.py` or `.pyw`) is read like an interpreter's script. `uv --directory`, `pnpm -C`, `env -C` and Rex's `-c` enter their directory, which becomes the inner command's working directory, while redirections stay in the shell's. An option outside a launcher's table, a directory the shell expands at run time, a launcher form without an inner command (`xargs uv run`, or `mk run` without `--`), an option after the inner command of a launcher that keeps parsing its own options (`npm exec`, `op run`, `dotenv`, `rex`) without `--`, and a package name that stands for a differently named binary (`npx dotenv-cli`) leave the launcher an unknown program. `dotenv -p NAME` prints a value from the `.env` it loads implicitly, which has no path operand to check.
- Where macOS and GNU tools share a name, options are read as macOS reads them: a program that stops reading options at its first operand on macOS, such as `sed`, `awk`, `du`, `cp` or `install`, takes a later option-like word as an operand, so where a GNU `du` comes first in `PATH`, `du . --files0-from=.env` reads `.env` without the guard reading it as a file list.
- A shell command line is read with that shell's own invocation grammar: `bash` and `sh` with Bash's, and `zsh`, `dash`, `ksh`, `csh` and `tcsh` with their own. The code after `-c`, the script operand or the standard input is checked as the commands it runs, in the dialect of the shell the command names; `sh` is read as Bash, including where `/bin/sh` is dash. Option values keep their effect: `bash --rcfile` and `--init-file` read their startup file, and `ksh -R` writes its file. A word the shell sets at run time where an option could stand, as in `bash "${MODE:--x}" 'cat .env'`, may select `-c`, so every later argument that some reading makes the code is checked as code, and arguments from that word on are read as files.
- `COMMAND_MODE=legacy` also puts macOS `ps` in legacy mode, where `-e` prints the environment; the guard reads `-e` with its default meaning, every process, whatever `COMMAND_MODE` holds, so `COMMAND_MODE=legacy ps -e` is permitted. In legacy mode `ps` also reads a trailing `t` in a first argument without a dash as `T` when an option follows, which the guard does not, so it reads `ps axt -E` as naming the terminal `-E`. A first argument with text the shell sets at run time, as in `ps "$PID" -E` or `ps e$FLAGS`, leaves the `ps` options it may hold, and those after it, unread.
- A variable the command has not assigned may hold a value the shell inherited, and an assignment the command makes only on some paths keeps that possibility: after `if false; then D=/tmp; fi`, `cat "$D/notes.txt"` is permitted without deciding what `$D` holds, and `cat "${FOO+.env}"` is denied. `unset`, `env -u` and `env -i` make a name unset for the shell or the child it starts, and an `export` that runs on only some paths leaves the child either the value or what the shell inherited. Conditions are not evaluated, so an assignment after `true &&` or in a `case` branch whose pattern matches the literal subject still counts as one that may not have run.
- Cargo's builtin subcommands treat `--root`, `--target-dir`, `--artifact-dir` and the operand of `cargo new`, `init` or `vendor` as write targets, `--manifest-path`, `--lockfile-path`, `--path` and `--sync` as reads, `--config`, `--git`, `--index` and `--target` as files cargo uses, and other operands and option values as names; the operands of `cargo run`, arguments after `--` and third-party subcommands go to a program the guard does not know, so they are names. Nightly `cargo -C DIR` is checked as entering `DIR`, but later relative arguments are resolved against the original directory.
- `sqlite3` reads its first operand as the database, at the path a `file:` URI names unless its last `mode` is `memory`, and the file `-init` names; the operands after the database are SQL text, so `sqlite3 app.db '.read .env'` is not checked as a read of `.env`, and a value option the guard does not list, such as `-lookaside`, can move which operand is read as the database. Unlike SQLite, the guard reads `file::memory:` as a file named `:memory:` in the working directory, a plain file name spelled like a URL, such as `FILE://dir/app.db`, as a URL, and a percent-encoded `=` in a query parameter as a separator, so `file:app.db?mode%3Dmemory`, which SQLite opens as `app.db` on disk, is not checked as a read of it.
- The query verbs of `diskutil` and `tmutil` read the metadata of the volumes and backups they name, and those of `dscl` name directory records; their other verbs are unknown programs.
- `gh search code`, `commits`, `issues`, `prs` and `repos` take their queries and option values, such as `--filename .env.local`, as what the search matches on GitHub, and `gh api` takes its endpoint and `-f` fields as names. `gh api` sends the file `--input` names and each `-F key=@FILE` value, other than `-` for standard input, so those are read. An option these commands do not document, and every other `gh` command, keeps the unknown-program roles.
- `mkcert` writes the files `-cert-file`, `-key-file` and `-p12-file` name and reads its `-csr` file; its operands name the hosts a certificate covers, and it stops reading options at the first of them, as Go's flag package does. An undocumented option leaves the words from it on unknown-program operands.
- Git pathspec magic is read for the path it names. `:(top)` and `:/` paths are resolved against the working directory rather than the repository root, `:(icase)` and `:(attr:...)` do not narrow the checked path, and exclusions (`:(exclude)`, `:!`, `:^`) select nothing, so a pathspec list of exclusions alone is checked like a git command without a path operand.
- Git can send file contents to a clean filter even when `git diff --name-only` or `git status --short` prints only names and status. The guard checks explicit paths in `git diff` as reads. A permitted status check does not guarantee that Git or its filters never read the files. To check index membership alone, use `git ls-files -- <path>`.
- A read whose target the program picks while it runs cannot be decided before execution: an interpreter opening a file itself, `git diff`, `git log -p`, or `git show` without a path operand, and a walk that reaches credential files it does not treat as hidden (such as `*.pem` under `rg`, `fd -x`, `tar`, or `cp -r`). Interpreter source given with `-c` or `-e`, in a here-document or through a pipe is not inspected for the files it reads or the secrets it prints, so `python3 -c "open('.env').read()"`, Python code that prints `os.environ` and piped source that runs `printenv` are permitted. The one exception is a Perl one-liner that runs its arguments as a command, such as `perl -e 'alarm 120; exec @ARGV' rg TODO .`, which is checked as that command. A read through an operating system service, such as `defaults export com.example.app -`, has no inferred protected read target.
- Code and names produced at run time are not inspected:
  - command output used as names or code, such as `cat $(echo .env)`, `for f in $(printf '%s\n' .env); do cat "$f"; done`, `env $(echo cat .env)` and `bash -c "$(echo cat .env)"`, including file-mediated names such as `echo .env > l; xargs cat < l` and `cat $(cat l)`, and filenames printed into `xargs` by an unmodelled producer (`ls *.pem | xargs cat`);
  - aliases and sourced stdin, such as `alias c='cat .env'; c` and `source /dev/stdin <<< 'cat .env'`;
  - embedded program languages, such as `sed 'r .env' public`, `sed 'e cat .env' public`, `awk 'BEGIN { getline < ".env" }'`, `awk 'BEGIN { system("cat .env") }'`, `vim -c 'read .env'`, `tmux new 'cat .env'` and `watch 'cat .env'`;
  - command strings a client defines, such as `GIT_SSH_COMMAND='cat .env' git fetch`, `git -c core.pager='cat .env' log`, `git -c alias.x='!cat .env' x` and `ssh -o ProxyCommand='cat .env' host`; generic option handling does not give every client-specific command string an execution model;
  - destinations a program generates at run time, so `d=$(mktemp -d); cp public "$d/file"` is permitted without deciding where it writes;
  - the output of a shell that reads a pipe while its source is uncertain, so in `printf 'echo public' | bash "${X:--s}" 'echo .env' | xargs cat` the name the `-c` reading prints does not reach the check of `xargs cat`.

  Literal bindings, function arguments, bounded loops and recognized pipeline/process-substitution producers are modelled. Their stdout keeps branch alternatives separate from sequential output; `printf` replaces its input, while `cat` and `tee` forward modelled input. Known shell code and read targets remain checked alongside unknown output.
- A wildcard without credential-identifying fixed text, such as `cat *`, `cat s*`, or a Grep glob `**/*.ts`, is not intersected with the credential catalog, so it can expand to a protected file. Ordinary source globs such as `**/*.{ts,tsx,js}` remain permitted under a public project root. Explicit sensitive patterns such as `*.pem`, `.env*`, `**/.aws/credentials` and `**/.ssh/id_*` are still denied; the guard does not list directories to determine wildcard expansions. A pattern with more fixed text after such a wildcard can still expand to a protected file: `cat .env*.txt` is permitted although `cat .env.txt` is denied, and so is a wildcard that completes part of a name, as `cat ~/.npm*` can expand to `~/.npmrc`. Without listing, the stored spelling is unknown, so a bracket class matches either ASCII case of a protected name: `cat ~/.[!s]sh/id_rsa` is denied as if the directory could be spelled `.Ssh`. Inside a bracket class only `[:name:]` classes are read; Bash `[=x=]` equivalence classes and `[.x.]` collating symbols are ordinary class characters, so `cat ~/.[[.s.]]sh/id_rsa` is not matched to `~/.ssh`.
- In `rg TODO tests/*.*`, default Bash and zsh skip `.env` but can select visible keys such as `local.key`. A ripgrep filter such as `-g '*.*'` can select hidden files. In `git diff -- tests/*.*`, Bash can pass an unmatched pattern to Git, whose pathspec also matches hidden files. For commit metadata only, use `git log --oneline -- 'tests/*.*'`. Quoting keeps the pathspec in one argument so the guard can recognize the listing.
- Git pathspecs can trigger `credential_file` even when no credential matches. For `git diff -- tests/*.*`, check the shell matches with `ls -d -- tests/*.*` and the index with `git ls-files -- 'tests/*.*'`. For `git show HEAD -- tests/*.npmrc`, list names with `git ls-tree -r --name-only HEAD -- tests`. Repeat for each parent (`HEAD^1`, `HEAD^2`, …) to include deleted paths. Run the original Git operation on verified public paths only. Report any gaps.
- A generic file name such as `config.json`, `hosts.yml` or `credentials` identifies a credential only together with its directory, so a wildcard pattern must spell one of those directories, or start a component with a dot where the directory is hidden. A positive filter glob only narrows its search root, so under a public project root a Grep glob `*/config.json`, `**/config.json` or `credentials` is permitted, as the same search without a glob is, while `.config/*/config.yml`, `.*/*/config.yml` and `.aws/**/credentials` are denied. A shell walk's name filter follows the same rule at any depth, so `grep -r --include=credentials` is permitted, while `--include='*.pem'` is denied.
- A client's credential store is also protected where the client reads it: in its default directory (`~/.aws`, `~/.docker`, `~/.kube`, `~/.gnupg`, Cargo's `~/.cargo`, gh's `~/.config/gh`, glab's `~/.config/glab-cli` and `~/Library/Application Support/glab-cli`, Pi's `~/.pi/agent`, Codex's `~/.codex`, Claude Code's `~/.claude`, Antigravity CLI's `~/.gemini/antigravity-cli`, Snowflake CLI's `~/.snowflake` and `~/Library/Application Support/snowflake`, dbt's `~/.dbt`, pnpm's `~/Library/Preferences/pnpm`, OrbStack's `~/.orbstack/ssh`, twg's `~/.config/twg` and `~/.twg`, Sentry CLI's `~/.config/sentry` and `~/.sentry`, pup's `~/.config/pup` and `~/Library/Application Support/pup`, slackcli's `~/.config/slackcli`), in each directory the user [declares](#declare-credential-directories), in the directory `CARGO_HOME`, `GH_CONFIG_DIR`, `GLAB_CONFIG_DIR`, `XDG_CONFIG_HOME`, `DOCKER_CONFIG`, `GNUPGHOME`, `PI_CODING_AGENT_DIR`, `CODEX_HOME`, `CLAUDE_CONFIG_DIR`, `SNOWFLAKE_HOME`, `DBT_ENGINE_PROFILES_DIR`, `DBT_PROFILES_DIR`, `TWG_CONFIG_DIR`, `SENTRY_CONFIG_DIR` or `PUP_CONFIG_DIR` names in the hook's own environment, following each client's precedence, and wherever symbolic links lead a default directory. A store is protected wherever its client documents keeping credentials there, including fallback storage the client uses only without a keychain, whether or not the client currently writes the file. Only the files that hold credentials are protected, so `cat ~/.codex/config.toml` and `rg token ~/.codex/sessions` are permitted. Reading those files, the store as a whole, or a directory that holds it below visible names, including one a wildcard names, is refused: `cat "$CARGO_HOME"/*`, `rg token "$XDG_CONFIG_HOME"`, `rg token ~/.pi`, `rg token ~/Library/Application\ Support` and `rg token ~/.config/*` are denied, and when `~/.config` links to `~/dotfiles/config`, so are `cat ~/dotfiles/config/gh/hosts.yml` and `rg token ~/dotfiles`. A walk reaches a hidden credential file, such as Codex's and Claude Code's `.credentials.json`, unless it skips hidden names, as `rg` and `ag` do without `--hidden` or a glob that selects the file: `rg token ~/.claude` is permitted, while a Grep call over `~/.claude`, `grep -r token ~/.claude`, `rg -g '*.json' token ~/.claude` and `cp -R ~/.claude /tmp/claude` are not, nor, when `~/.claude` links to `~/dotfiles/.claude`, is `rg -g '*' token ~/dotfiles`, whose glob enters `.claude`.
- Name filters narrow a walk of a directory that holds a store. When a walk's filters bound the file names it reads, as described in [How the guard decides](#how-the-guard-decides), or a Grep call's globs do (its `type` does not), the walk is refused only if a filter matches a store's credential file name, ignoring case, or the walk reaches a `private-keys-v1.d` directory or a [declared](#declare-credential-directories) directory, whose files have arbitrary names: when no declared directory lies under `~/.config`, `rg -g '*.lua' foo ~/.config` and `grep -r --include='*.lua' foo ~/.config` are permitted, while `rg -g '*.yml' foo ~/.config` is not. A directory whose name marks it as a credential directory, such as `~/.aws`, stays refused whatever the filters; where a link leads it to a directory without that name, such as `~/dotfiles/aws`, only its store's credential files are protected there, for filtered walks as for reads by path.
- A store variable is read from the environment the hook's consumer was started with, which can differ from the command's: a value set only in a shell profile the consumer did not load, assigned within the command, or not an absolute path, such as one starting with `~`, is not used. Variables that name a credential file rather than its directory, such as `KUBECONFIG` and `AWS_SHARED_CREDENTIALS_FILE`, and command options such as dbt's `--profiles-dir` and Snowflake CLI's `--config-file`, do not locate a store, and a `profiles.yml` that dbt finds in a project or the current directory is not a store. The guard does not model dbt or Snowflake CLI, so an option naming a store, as in `dbt run --profiles-dir ~/.dbt`, is a name like any operand of an unknown program. In a relocated directory that nothing above describes, including where a link leads a variable's directory and a default directory reached only through bounded or cyclic aliases, only a name that identifies a credential by itself, such as `auth.json`, or together with the directories it is listed under, such as `.config/gh/hosts.yml`, is protected, so `cat ~/xdg/glab-cli/config.yml` and `cat ~/xdg/gh/hosts.yml` are permitted. [Declare](#declare-credential-directories) such a directory, and add it to the consumer's read restrictions as well, such as Claude Code's `sandbox.filesystem.denyRead` for shell commands and a `Read(...)` deny rule for its file tools. A store row lists fixed file names, so a credential file whose name a client derives from a session or a host, such as pup's token file for a host outside Datadog's site list or Inngest CLI's `oauth-credentials-*.json`, is not protected, nor is a directory of such files under `~/.config`, such as slackcli's `browser-profile`, Sentry CLI's `backups` or twg's `auth-storage`, because a directory entry there would refuse every filtered walk of `~/.config`; `SLACKCLI_BROWSER_PROFILE` does not locate a store either. pup's `config.yaml` stays readable although pup also reads `api_key`, `app_key` and `access_token` from it. Declare those directories, and pup's when its `config.yaml` holds any of those values.
- Cargo reads a project's `.cargo` directory as configuration and its credentials only from its home, so a project's `.cargo` is not a store: `rg token .cargo` and `git diff -- .cargo` in a project are walks like any other. Cargo's credentials file names stay protected in every `.cargo`, so `cat .cargo/*.toml` is refused while `cat .cargo/config.toml` is not.
- Search filters apply below directories. A named public file, including a link resolved to one, has no children. The guard checks the file itself and checks any other search roots separately. It treats missing paths and shell wildcards as possible directories. Both `search_filter` and `shell_pattern` show possible matches. [List names using the original selector](#keeping-a-search-complete) to check which public files to search.
- Positive Grep tool globs and shell search globs (`rg -g`, `--glob`, `--iglob`, `grep --include`) without a path separator match basenames at any depth under the search root. Globs containing a separator keep their complete relative path; a glob with a `..` component selects nothing, and negative globs do not add read targets. Without `--hidden`, ripgrep still enters each hidden file or directory a positive glob matches. The guard therefore checks hidden names when any glob's last component can match a dot name: `rg -g '*.npmrc' .` and `rg -g .aws -g credentials .` are denied, while `rg -g credentials .` is permitted because ripgrep does not enter `.aws` for it. A file one glob selects is checked below each hidden directory another glob enters, so `rg -g .config -g hosts.yml .` and `rg -g '*' -g credentials .` are denied, while `rg -g '*.ts' -g credentials .` is permitted because `*.ts` does not enter `.aws`. The Grep tools and `grep --include` always reach hidden names. Claude Code's Grep splits its `glob` at whitespace, then at commas in any piece without both `{` and `}`, and passes each piece as its own `--glob`, so each positive piece is checked as a filter and `!*.jsonl, .env` still reads `.env`; Pi's Grep passes the whole value as one `--glob`.
- The Claude Code and Pi Grep tools run ripgrep with `--hidden`, so a Grep call under a public root also searches hidden files its ignore rules do not exclude, such as an untracked `.env` outside a Git repository. A shell search glob whose last component matches any name, such as `rg -g '*' .` or `rg -g 'src/**' .`, does the same. The guard checks the root and glob, not the hidden descendants of a public root, and checks a shell `rg --hidden`, `grep -r` or `find` over a project the same way, so any of them can read an untracked `.env` in the project.
- Claude Code's shell runs `grep` as its embedded ugrep with `--hidden`, so without `-r` a directory operand, including one a wildcard expands to, reads the regular files directly inside it, hidden ones too, except those the directory's `.gitignore` excludes. The system grep that Codex and Pi run, and that `command grep`, `xargs grep` and child shells reach, reads nothing from a directory operand. The guard checks a non-recursive grep operand as the path it names, so under Claude Code `grep TOKEN ~` can read `~/.npmrc` and `grep TOKEN .` an untracked `.env`, while a store, credential or `.ssh` directory operand is still refused.
- A walk narrowed by name filters can still read:
  - a file its filter names inside a nested private `.ssh` directory, or a `private-keys-v1.d` directory outside the stores above, below the search root, such as `--include=id_rsa`;
  - a credential or environment variant that only a wildcard selects, such as `auth.json.bak` under `--include='*.bak'` or `.env.local` under `--include='*.local'`;
  - names that a command between `find` and `xargs` rewrites, such as `sed`;
  - a name containing whitespace, which `xargs` splits into separate paths;
  - a credential directory that only a wildcard selects for a consumer that walks it, such as `find . -name '.a*' | xargs rg foo`;
  - a name an `fd` regular expression selects, as in `fd -H '^\.env' -X cat`, and a credential name that `fd` without `-H` shows, as `prod.env` under `fd -e env -X cat`.
- A command handed the names a walk prints is checked as a read below the walk's directories only where it reads them as files or runs code that may read them. A name that the command moves rather than reads is left to operating system read restrictions. Names that reach a command through a command substitution, a variable, a `read` loop or a file are not traced back to the walk that printed them.
- Some shell state is not evaluated, so the paths it computes are not checked:
  - `read`, `mapfile` and `readarray` bind runtime-unknown values, so `read -r f <<< .env; cat "$f"` is permitted. `readonly` bindings (`readonly f=.env; cat $f`) are not tracked.
  - Arithmetic follows command substitutions written directly in the expression or in quoted `let` text, but not one nested inside another parameter expansion (`let 'a[${x:-$(cat .env)}]'`) or a variable value that contains code (`a='b[$(cat .env)]'; echo $((a))`).
  - Zsh parameter modifiers such as `${f:r}` are not applied, so the modified word is not checked as a path. Zsh array subscripts without braces are read as Bash reads them, so `zsh -c 'F=(.env x); cat $F[1]'` is not decided as a read of `.env`.
  - An unquoted expansion after literal text, such as `./$V`, is taken to start with that text; an option-like word that field splitting would start inside it is not considered.
  - A quoted `$*` whose arguments are all literal is joined with a space whatever `IFS` holds, so `IFS=; set -- . env; cat "$*"` is not decided as a read of `.env`.
  - When several names in one word may each hold an assigned value or what the shell inherited, the word is checked with the names all assigned, all inherited or all unset, not with a mixture, so `if test "$F" = y; then A=~/.ssh/; fi; if test "$G" = y; then B=config; fi; cat "$A$B"` is not decided as a read of an unknown file in `~/.ssh`.
  - A value that an alternative gives only if an inherited name is set, as after `X="${FOO+.env}"`, may be empty however the name is assumed, so a later colon test takes its default and `cat "${X:-public}"` is not decided as a read of `.env`.
  - The required-value operator is not evaluated, so `X=.env; cat "${X:?missing}"` is not decided as a read of `.env`.
  - A colon test on an array element, or on the array's own value, takes its default without reading the element, so `A=(.env); cat "${A[0]:-public}"` is not decided as a read of `.env`, while `A=(public); cat "${A[0]:-.env}"` is refused.
  - A word the shell sets at run time where `env` reads its options is taken as the text its default gives, so in `export X=.env; read V; env -u "${V:-X}" bash -c 'cat "$X"'` the child is checked with `X` unset, although `V` may name another variable.
  - `CDPATH`, zsh `cdpath`, `cd -` and zsh's two-operand `cd old new` are not followed; `cd` takes its first operand as written, as in `CDPATH=~/Library; cd Containers; cat x/data` and `OLDPWD=~/.ssh; cd -; cat id_rsa`. A tracked `cd` does not record the previous directory, so `$OLDPWD` afterwards is runtime-unknown (`cd ~/.ssh && cd /tmp && cat "$OLDPWD/id_rsa"`). Directory-history expansion (`OLDPWD=~/.ssh; cat ~-/x`), the global physical-directory mode selected by `set -P` (`set -P; cat link/x`) and zsh `hash -d` named directories (`hash -d c=~/Library/Containers; cat ~c/x/data`) are not tracked either.
  - Shell options that change expansion are not tracked, so `shopt -s dotglob; cat *`, `setopt globdots; cat *` and `setopt CHASE_LINKS; cat link/x` are permitted. A word that Bash and Zsh expand differently, as in `a=(public)#`, and a dynamic rewrite such as `eval "val=\$$v"` are not checked either.
  - `GIT_DIR` and `GIT_WORK_TREE` do not redirect a git command's repository (`GIT_DIR=~/Library/Containers/x git log`), while `--git-dir` and `-C` operands are checked.
  - `env`, `xargs` and the launchers above are unwrapped only as shell command prefixes; inside another program's command list, such as `find -exec` or `fd -x`, they are unknown programs, and the command they would run, including `sh -c` code and `env -S` strings, is not inspected (`find . -exec env sh -c 'cat .env' \;`). A prefix is recognized by its file name, so one run from a path inside App Data (`~/Library/Containers/x/uv run app.py`) is unwrapped without checking its own path, and one that enters another directory is not checked at the directory it starts in (`cd ~/Library/Containers/x && uv run --directory /tmp app.py`).
- Docker build contexts (`docker build ~/.ssh`) and the values of `--build-context`, `--cache-from`, `--cache-to`, `--output`, `--ssh`, `--metadata-file`, and `--security-opt` are treated as names without file-access targets. Examples include `docker build --build-context x=~/.ssh .`, `docker build --ssh default=~/.ssh/id_rsa .`, and `docker build --metadata-file ~/Library/Containers/harness/x .`. Container command words in `docker compose run app cat .env` and `docker compose exec app cat .env` are not analysed as shell commands.
- Some client file settings remain unmodelled: the library path in `ssh -o SecurityKeyProvider=~/Library/Containers/harness/provider.dylib host`, the values of `git clone --reference ~/.ssh/repo url`, `git clone --template ~/.ssh url`, and `git clone --separate-git-dir ~/.ssh/repo url`, and the target of `git worktree add ~/.ssh/x`. Modelled stdin consumers include `curl -K -`, `curl -T -`, and `wget -i -`; protected input redirections and sensitive working directories are checked.
- A listing whose output reaches only the agent is read with the options the call spells: Git configuration the call does not set, such as `log.follow` in a configuration file or a `GIT_CONFIG_*` variable, and options a program takes from its environment or a configuration file are not read. Names and object IDs the agent has seen can appear in a later call, which is checked on its own.
- A command that prints a secret it is allowed to read, such as `gcloud auth print-access-token`, has no path to check, so the guard lists the subcommands it knows and cannot list them all. Without each program's option grammar, the options before and between the subcommand words are read once all as flags and once all as taking the next word, so a mixture of both kinds there is not recognized, and an option value that spells a subcommand word or a credential key is taken for one, which refuses `pnpm --filter get run test-auth`, while an option value in the last word is taken for the key, so a `config get` that names no key there is not recognized as printing every setting.
- The guard bounds its own work, and a call that reaches a bound is permitted with part of it unchecked; protected reads it found earlier are still denied. A simple command whose word expansion has more than 16,384 fields, or that expands while a modelled value exceeds 262,144 bytes, which repeated doubling such as `a=$a$a` or `set -- "$@" "$@"` reaches within a few statements, is not checked, while the statements after it still are. A path or glob whose brace or extglob alternatives need more than 1,024 spellings, counting partial expansions (a product of nine two-member groups), ends the check, leaving the rest of the call unchecked. A loop that has not settled within the inspection budget, such as `s=public; while true; do s="$s/public"; done`, stops being repeated, and the statements after it are still checked. The repeated passes of each loop, together with the loops inside them, may expand 1,024 words; the pass that reaches that count is finished with each further word cut to its first few spellings, and the loop is not repeated again, so a value that needs a later pass, or a spelling beyond the cut, is not checked. First passes are checked in full, so a loop whose first pass multiplies alternatives, such as conditional appends to one list in a nested `for` over many names, takes longer with each name and can reach the deadline.
- A multi-line command is checked up to the first line Bash cannot parse, because Bash runs the lines before it. Finding those lines takes time for each line, so a command of thousands of lines whose last compound command is never closed reaches the deadline and is blocked.

### Which file a path names

These limits concern which file a path names when the command runs, compared with when the guard checked it.

- Protected names are compared after the case folding the default APFS volume applies, so `~/.ßh` and `~/Library/Containerſ` name `~/.ssh` and `~/Library/Containers`.
- App Data traversal checks lexical protection before each probe and uses readlink alone. SSH identity comparisons additionally use stat/inode metadata after lexical checks; private-key spellings are decided without stat.
- For an unresolved shell operand or redirect, the fixed prefix may be resolved while the uncertain suffix is judged lexically. A suffix is protected only where its names identify a credential without a location, so `cat "$d/.codex/auth.json"` is denied, while `cat "$d/.dbt/profiles.yml"` is permitted because only its place in HOME marks dbt's store. Working directories and iterator roots with an unresolved leading expansion, such as `cd "$d/app-link"; cat public` or `find "$d/app-link" -type f`, can lack a fixed path to probe.
- Earlier commands do not update the preflight filesystem model, so `ln -s .env public-link; cat public-link` is not decided as a read of `.env`; a later call that reads the link resolves its target. Moving or hard-linking protected content to an unprotected name is refused instead, including `mv .env public-moved; cat public-moved`.
- Claude Code and Pi tool paths remove each `..` together with the name before it, then follow links, as those tools do, so `link/../x` names the `x` beside `link`; in a shell operand the kernel follows `link` first and `..` leaves its target. The working directory in the hook input, and a `..` that climbs above a relative tool path into it, keep kernel resolution.
- Child links followed by a recursive program (`rg -L CANARY .`, including a search glob through such a link, `rg -L -g 'link/x' CANARY .`) and a wildcard that expands to a link (`cat da*/x` when `data-link` leads elsewhere) are not exhaustively resolved; a literal link operand can still be resolved and denied.
- A path below a directory the user cannot search, such as `/var/db/locationd/clients.plist`, cannot be resolved, so its check fails with `probe_fault` and the call is blocked. A directory in the [credential directory declaration](#declare-credential-directories) below such a directory blocks every call the same way.
- macOS `/.nofollow` and `/.resolve/<device>` path prefixes are checked using the remaining absolute path, including when a symlink names one of these aliases. Inode-addressed `/.vol` paths are not resolved, so a call that names one is permitted.
- The declaration's write protection follows the links that lead its directory or file, not other links or aliases of the directories above them. It also does not work out which entries a copy, move or link creates from the contents of a source directory or the matches of a pattern, or which paths a removal receives from an earlier command. Such calls are not decided as changes to the declaration.
- `/dev/fd/N` path operands belong to the executing process, not the checker. They are not checked, and the checker does not probe its own descriptors. Numeric redirection duplicates and moves retain modelled pipeline/process-substitution input routing. File redirections are checked independently, so a protected redirection is still denied.

### Refusals of calls that name no protected file

The guard refuses these calls although the command may name no protected file.

- A protected name is refused for what it can hold, not for what is there: a read is refused when no file exists at the path, when the file holds no secret, such as a project `.npmrc` that only sets a registry, and when a `.pem` file holds only a certificate. Telling these apart would take reading the file, and a file that is absent when the guard checks can be created by an earlier command of the same call. The refusal names what answers instead. For a certificate, `openssl x509 -in <file>` prints its fields and never a key stored beside it, so it is permitted, while other `openssl` commands and a redirect or pipe of the same file are refused.
- Data arguments can be read as paths: `yq -o json '.key' data.yaml` is refused although `.key` names no file, while `yq -o=json '.key' data.yaml` and `jq '.[].key' data.json` are permitted. `git log`, `git diff` and `git show` keep the values of their search, filter and limit options, such as `-S`, `-G`, `--grep`, `--author` and `-n`, as data, so `git log -S .key` is permitted. The line range and the file name of `-L` may each contain a colon, so the text after every colon is checked as the file, and `git log -L 1,2:release-notes:.npmrc` is refused although its file is `release-notes:.npmrc`. From the first word whose argument count the check cannot establish, every argument is checked as a path: an unquoted pattern such as `jq .[0].key data.json`, an unquoted expansion such as `$r` in `jq --arg r $r '.[].key' data.json`, or a list such as `"$@"` in `f() { jq "$@" data.json; }; f .key`. Quoting a single value or filter keeps it data. A word whose leading text the shell sets at run time could be an option, so arguments from that word on are read: `curl "${V:---url}" client.key` reads `client.key`, which `curl --url client.key` takes as a URL. Such a word also leaves the filter, pattern or script before it open, because an option there can make that word a file, so `jq '.key' "$f"` and `grep .key "$f"` read `.key`, while `jq '.key' data.json` keeps it a filter. In `rg -g* .key .` the shell can produce a bare `-g`, so the guard also checks `.key` as a file. The same applies to `rg -g"$G" .key .` when `$G` could be empty. In `rg -g*.rs .key .`, every expansion retains the `.rs` suffix and supplies a filter value. The guard keeps `.key` as the search pattern, as it does for `rg -g'*.rs' .key .` and `rg --glob="$G" .key .`.
- A pattern, substring or case operator on a value that depends on what the shell inherited is also checked as the whole value, because the pattern may not match at run time, so `X="${FOO:-.env}"; cat "${X:0:1}"` is refused although one character cannot name `.env`.
- Names that a walk of a credential directory hands to shell or interpreter code count as read whatever the code does with them, so `find ~/.aws -type f -exec sh -c 'stat "$1"' sh {} \;` is refused although `stat` reads only metadata. A path passed straight to `sh -c` as an argument is treated the same way.
- A walk anywhere in the part of a pipe before `xargs` counts as the source of the names `xargs` hands on, even when another command there prints them, so `find ~/.aws -type f -exec echo README.md \; | xargs cat` is refused like `find ~/.aws -type f | xargs cat`.
- `ls`, `rg`, `grep -r`, `zgrep`, `gzcat`, `diff` and editors such as `vim` on one App Data path are refused, because each can list or recurse into a directory and the guard cannot tell a file from a directory without probing the path, which would itself raise a permission prompt. `ls -ld` and `grep` without `-r` read only the path they name and are permitted.
- A shell command whose working directory is inside an App Data container, a private `.ssh` directory, or a credential directory such as GnuPG's `private-keys-v1.d` or one in the [declaration](#declare-credential-directories) is refused, even when it names one file such as `cat notes.txt`; name the file by its full path from another working directory instead.
- A copy or move of a directory named `agent-guard` into the directory that holds agent-guard's configuration directory, such as `~/.config`, is refused as a change to the declaration even where it would not create `agent-guard` there: `cp -R backup/agent-guard/ ~/.config` copies only the directory's contents, and a move to that directory while it does not exist yet renames the directory itself.
- curl's verbose and trace output is refused whenever the command line passes a credential input, even one that sends nothing or that a later option turns off: an empty `--cookie ''`, an empty `-H 'Authorization:'`, a header whose name only contains `AUTH`, such as `X-Author`, and `-v --no-verbose` with `-u`.

## Operating system read restrictions

The hook installs no operating system read policy. Paths chosen inside an external script or runtime configuration remain outside a command text preflight check and need an operating system restriction. The [read-enforcement experiment](../experiments/README.md#recorded-results) compares guard decisions and OS restrictions across direct operands, inline literals, external scripts and runtime configuration paths.

The runtimes' own sandboxes are one such restriction: [Claude Code](https://code.claude.com/docs/en/sandboxing) and [Codex's Seatbelt implementation](https://github.com/openai/codex/blob/main/codex-rs/sandboxing/src/seatbelt.rs) use Seatbelt. A sandbox launch failure before the command starts does not establish a read denial or show whether Seatbelt is available on the host.

[Apple's container access rules](https://developer.apple.com/documentation/security/accessing-files-from-the-macos-app-sandbox) tie TCC access to another app's container to the recognized client identity and the user's grant; an allowed app may access other app containers until it exits. An absent prompt does not identify whether the shell, hook or child is the responsible client. [App Sandbox](https://developer.apple.com/documentation/xcode/configuring-the-macos-app-sandbox) belongs to the owning app's entitlements, while [Endpoint Security](https://developer.apple.com/documentation/BundleResources/Entitlements/com.apple.developer.endpoint-security.client) requires its client entitlement. macOS 27 [AppSettings privacy defaults](https://developer.apple.com/documentation/devicemanagement/appsettings) configure consent defaults, not arbitrary file read restrictions.

For managed Macs, the [App Data profile generator](../cmd/agent-guard-profile/main.rs) creates an unsigned policy for an explicitly selected client and prints the exact inspection, MDM deployment, and test steps. Run this optional tool with Cargo from a checkout of the release being evaluated:

```sh
cargo run --bin agent-guard-profile -- --instructions
```

Follow the printed prerequisite, attribution, deployment, and test steps before applying a profile. They use [Apple's deployment requirements](https://support.apple.com/guide/deployment/privacy-preferences-policy-control-payload-dep38df53c2a/web) and the reviewed [PPPC schema](https://github.com/apple/device-management/blob/09f249a06e7e3289930bf6d05f38fb562f748ebf/mdm/profiles/com.apple.TCC.configuration-profile-policy.yaml). A successful installed-package check or plist validation does not prove OS enforcement.
