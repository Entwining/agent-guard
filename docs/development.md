# Development and release

This guide is for maintainers who change, check or release `agent-guard`. Installation and the public behavior contract live in the [setup guide](setup.md); engineering rules live in [AGENTS.md](../AGENTS.md).

## Toolchain

rustup selects the Rust toolchain from `rust-toolchain.toml`. `make check` also needs cargo-nextest and cargo-deny, and `make build` needs cargo-about, all on `PATH`:

```sh
cargo install --locked cargo-nextest
cargo install --locked cargo-deny
cargo install --locked --features cli cargo-about
```

The install step of the [check workflow](../.github/workflows/check.yml) prints the versions CI uses; install those with `--version` when a local result differs from CI. `cargo deny` fetches the RustSec advisory database, so `make check` needs network access.

The merge queue runs `check` on Linux, as do pull requests limited to root Markdown files, `docs/`, `VERSION` or `.agents/skills/release/SKILL.md`. Linux skips tests that depend on macOS. The rest need `/usr/share/firmlinks` to exist. An empty file is enough.

Other pull requests run on macOS, including when the path comparison fails. When the repository variable `GROUNDBOX_MACOS` is `true`, branches in this repository use Groundbox. Forks always use GitHub. If Groundbox runs out of minutes, set the variable to `false` before starting a new run. [The retry workflow](../.github/workflows/rerun-unacquired.yml) covers jobs GitHub cancels for lack of a runner.

## Development checks

Keep build outputs and evidence outside every checkout; `make` refuses a Cargo target directory inside one, because integration tests place their scratch evidence under it. Reuse one target directory across runs, since each new one holds a full set of builds:

```sh
export CARGO_TARGET_DIR=/absolute/path/outside/checkouts/agent-guard-target
out=/absolute/path/outside/checkouts/agent-guard-evidence
make check
make build OUT="$out/package"
cargo run --locked --bin agent-guard-verify -- "$out/package/bin/agent-guard"
```

`make build` stages the runtime package in `OUT`, including `LICENSE-THIRD-PARTY.md`, which cargo-about renders from `about.toml` and `about.hbs`. When a dependency update changes a license file that `about.toml` clarifies, cargo-about drops the clarification with only a warning and `make build` fails; review the changed file and update its clarification.

The [installed verifier](../cmd/agent-guard-verify/main.rs) runs the protocol cases against an assembled package, `bin/agent-guard` with the adjacent `VERSION`. It records the executable's hash and version and fails unless every case passes; it does not prove hook loading or the entry's deadline and crash behavior. To evaluate an installation, run it from a checkout of the release being evaluated and pass the absolute installed executable, for example `/opt/homebrew/opt/agent-guard/bin/agent-guard`. The verifier is not part of the runtime package.

The [synthetic runtime and lifecycle harnesses](../tests/harness/README.md) cover hook loading and the entry's deadline and fault handling, which the verifier does not. Check registration and runtime acceptance separately before replacing an installation.

## Measuring denials

The [denial measurement](../examples/denials/main.rs) estimates how many real denials were false positives and what each cost the agent. It reads the local `sessidx` session index, whose text is already redacted, and never opens a session log or a denied target:

```sh
cargo run --locked --release --example denials -- export --since 2026-11-13 --until 2026-12-13 --out "$out/denials.jsonl"
cargo run --locked --release --example denials -- report --ledger ~/.local/state/agent-guard/denial-labels.json --worksheet "$out/worksheet.md" < "$out/denials.jsonl"
```

Standard output carries only counts, shares, rule identifiers and outcome counts. The export and the worksheet quote session commands, paths and ledger reasons, so both commands create them readable only by their owner and refuse to replace an existing file; keep `$out` outside the repository.

The export holds each denial with its call, its session and the events that followed in that session. It marks a denial excluded when its session ran in this repository, a checkout or worktree whose directory is named `agent-guard` or starts with `agent-guard-`, or in a temporary directory, where guard probes run; the report counts both. It takes each denial from the transcript event that first recorded it, so history copied into another transcript does not count again, and counts checker errors, coverage refusals and hook failures, which carry no reason, apart from policy denials.

The report re-evaluates each denied call with this checkout's parser and rules and reduces it to a skeleton: programs, flags, pipe consumers and the protection classes of their targets, with literals dropped. A call whose shape cannot be located keys on the denial itself. After each denial it classifies what the agent did next from the exported events: followed the denial's advice, wrote or ran a new script, retried, dropped the target, reworked the call, or ended the turn. The calls the current rules still block are those the re-evaluation denies or refuses, whatever their labels say.

The ledger is a JSON object keyed by skeleton, kept outside the repository because its reasons describe private sessions:

```json
{"credential_file | shell grep -c <credential> | trigger=credential": {"label": "false_positive", "kind": "deliberate", "reason": "grep -c prints a count.", "by": "model:claude-opus-5-5 2026-12-13"}}
```

A label is `true_block` when the call would have shown the agent protected content, `false_positive` when it would not, and `unclear` when the exported evidence cannot tell. A false positive's `kind` is `retired` when the current rules no longer deny it, `defect` when the guard misjudges against its own contract, `limit` for a known limit in the setup guide, and `deliberate` when the contract denies the call by design. `by` names who labeled it. The report scores labeled skeletons and counts labels to recheck: `retired` ones the current rules still block, and others they now allow. The worksheet lists the false-positive skeletons with their reasons and the unlabeled ones with samples and a stub to fill in. Before trusting a label on a skeleton with several denials, check its samples agree; a skeleton that mixes outcomes is labeled `unclear`.

The measurement has limits. Redacted paths can hide a protected target, so the current build may allow a call it would otherwise deny. Each call is evaluated in its session's starting directory, and re-evaluation leaves out the consumer's credential directory declaration. A Codex code-mode script that builds commands from variables yields only its literal commands. Denials recorded before the guard named a trigger key only on their command.

## Release

This project remains in `0.x` until the maintainer explicitly prepares `1.0.0`. Until then every release raises the patch version, including one that widens or narrows the scope of what the guard blocks or allows. The [release workflow](../.agents/skills/release/SKILL.md) owns authorization, version selection, preparation folding and tag safety.

`VERSION` is the single version owner. Pull requests add their entries to `docs/releases/unreleased.md` under a `# Unreleased` heading as they land. For a release, open a pull request that updates `VERSION` and renames that file to `docs/releases/<version>.md` with the heading `# v<version>`, and land it through the merge queue. Then create an annotated `v<version>` tag on the commit that landed on `main`, not on the branch commit, and push it only after the release gate clears. The notes become the GitHub Release body, where a relative link does not resolve, so link to repository files through absolute URLs: an unreleased entry points at `main`, and the release commit repins those links to the tag.

Pushing the tag starts `publish.yml`, which checks the version and notes, refuses a commit whose merge queue run of `check` did not succeed instead of running the checks again, creates the GitHub Release from the notes, and notifies the [Homebrew tap](https://github.com/Entwining/homebrew-tap#upstream-contract), which owns formula PRs, bottle publication and recovery. Verify the Release, the formula's pinned tag and commit revision, and a built installation before declaring a release complete.

The formula installs the package staged by `make build`, so packaging changes belong there and ship with their upstream release. A change to `make build`'s interface (`OUT`, `CARGO_TARGET_DIR`) or to the tools it runs also needs a tap pull request that builds the version the formula currently pins: add a build dependency before the release that needs it, and remove one after.

If a job fails, inspect the Release and tap state before retrying; an existing Release is reused and only its tap notification is repeated.
