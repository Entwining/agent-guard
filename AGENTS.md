# Agent Guard engineering contract

`agent-guard` checks supported tool calls for protected macOS application data access through registered pre-tool hooks. Runtime registration and operating system access policy belong to the consumer, outside this package. `docs/setup.md` owns the public contract and known limits.

The production implementation and its development tools use Rust. Historical implementations belong to Git history. The production entry is `bin/agent-guard`, beside the compiled `agent-guard-native`; `cmd/` owns development executables. A source change does not update the installed hook or authorize a release or client configuration change.

## Before changing the implementation

The guard denies a call only for a protected target it recognizes together with an operation that exposes it, or for a command that prints a secret. A program it does not know, syntax it does not model and a target it cannot resolve let the call proceed with a recorded coverage gap, while a checker fault, malformed event or deadline blocks it. An unrecognized target is therefore a known limit rather than a fail-open, unless a change stopped recognizing it.

A finding changes the implementation when it is a regression against the previous release, a fail-open that a change introduces, or a wrong decision on a spelling agents issue in ordinary work. A deliberately constructed or rare spelling becomes a known limit in `docs/setup.md`, left to operating system read restrictions, rather than a new mechanism; a mechanism earns its code only by covering a whole class of ordinary spellings. Reopen the architecture only when the same defect class recurs at several owners or a fix would have to key on a command's shape.

`src/shell/` turns shell syntax into command records, `src/targets.rs` and `src/targets/` infer read/write roles, `src/filesystem.rs` and `src/filesystem/` resolve resource identity, and `src/policy.rs` decides protection and workflow advice. `src/adapters.rs` owns consumer decoding and framing; `src/entry.rs` orchestrates native execution and owns the runner and checker boundaries. Correct target roles in the program adapter rather than adding a policy rule keyed to a command's shape. Option values are bound by `src/options.rs` from a grammar the program's owner declares; extend that grammar rather than scanning argv for an option. Keep secret-dump handling at its existing rule owner rather than growing a speculative command list.

- Read [Rust instructions](src/AGENTS.md) before changing `src/`, `tests/*.rs`, `examples/` or `Cargo.toml`.
- The consumer adapter decodes the fields and spellings a consumer delivers to its hook. A spelling that the consumer's source or a captured event shows it rejects or rewrites before the hook is not adapter input; while delivery is unverified, keep decoding a field whose omission would let a protected target pass, and drop only a field whose omission fails closed as malformed input.
- Check lexical protected paths before probing filesystem identity; a preflight probe must not perform the protected read it is meant to prevent. `src/AGENTS.md` owns the filesystem probe and glob boundaries.
- Preserve the public failure contract when changing the shell entry, runner or checker. Operational errors must not become permission to proceed, and cancellation must include child completion and reaping. Keep internal deadlines below the consumer's hook timeout. Workflow advice must not override a protection decision.
- Do not add an agent-editable allowlist, bypass switch or equivalent configuration, an `ask` decision or a model judge; task authorization belongs to the runtime's approval flow. Keep the built-in protection catalog self-contained rather than dependent on user dotfiles; a consumer's credential directory declaration may only add denials, never permit, narrow or remove one, and agents may not change it. Each denial must provide a concrete safe alternative.

## Verification

`make check` owns the mechanical checks. Keep contract fixtures in `tests/fixtures/`, naming a new file after the behavior partition it covers rather than the batch or review round that produced it; assert verdicts, public exit codes, denial reasons and advice, including absent advice. Do not test source strings or the absence of a retired implementation. Keep installed protocol, hook loading and lifecycle evidence separate; [lifecycle checks](tests/harness/README.md#instrumented-lifecycle) must instrument the child rather than infer its completion from the parent.

- For each new or changed rule or mechanism, temporarily remove or break it, observe a relevant test fail, restore it, and report both the failing test and the recovered result. Break it toward the weaker decision, and let only that mechanism reach the row's protected target: deleting an option from a program's grammar, whose value then falls back to being read as a path, or a row whose target a neighbouring mechanism also reaches, keeps the test passing without detecting anything. A test that cannot detect the change needs a stronger assertion or removal; explain any mechanism that cannot be ablated safely.
- Every concurrent construct needs a measured latency, throughput or behavior benefit on its actual workload; prefer a synchronous alternative when it is equally fast. Race correctness and timely child reaping are separate obligations from performance.
- Compare latency between release builds through the production entry, excluding build time and the first run of each newly built binary, which pays a one-time macOS launch cost. Pair each run with the baseline in the same quiet session, and record the load before and after. In-process timings, stress-row means and microbenchmarks are diagnostics, not acceptance.
- Fixtures contain only synthetic, machine-independent inputs and behavioral expectations; derive HOME-dependent paths from the test's own temporary root. Tests assert product behavior and account for each consumed row, rather than checking fixture provenance, self-consistency or fixed corpus totals; exact values belong only to a documented behavior partition or resource boundary.

## Documentation and release

Keep the root README focused on purpose and capabilities; installation, registration, removal and verification commands belong in `docs/setup.md`.

A pull request whose change readers of the release notes need, such as observable behavior, compatibility or a required action, adds or updates its entry in `docs/releases/unreleased.md`, written as the release skill's Release notes section describes; a later pull request that changes the same behavior updates that entry. Release actions follow the [repository-local release skill](.agents/skills/release/SKILL.md) and the workflow that owns publication. Runtime acceptance does not authorize changing machine permissions. Use type-prefixed commit subjects (`type: summary` or `type(scope): summary`).

Merge a pull request by squashing, the only merge method the repository allows: `gh pr merge <number> --squash --auto --match-head-commit <sha>`, given the head SHA whose checks you read, merges once the required checks pass; drop `--auto` once they have passed. `main` requires the branch to be up to date with it, and auto-merge does not update the branch, so when `main` has moved past the branch's base, rebase the branch, push it, and wait for its checks again. Keep one commit per pull request, since its message becomes the squash commit's; work that needs several commits goes into separate or stacked pull requests.

## Dependency updates

Before changing `.github/renovate.json`, or deciding how a dependency's updates are grouped, delayed, or merged, read the shared Renovate policy in full: `gh repo read-file skills/renovate/SKILL.md -R Entwining/renovate-config`.
