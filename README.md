# Agent Guard

Agent Guard checks Claude Code, Codex, Pi and Antigravity CLI tool calls on macOS before they run. It blocks home-directory scans and credential reads, then tells the agent what to do instead.

A scan from `~` enters other apps' data under `~/Library`. macOS records this as App Data access. This can trigger repeated permission prompts. Broad reads can pull `.env` files, private keys or the whole environment into the agent's context.

## Keep searches inside the project

The guard blocks scans rooted at `~` or `~/Library` before the tool runs:

```text
$ rg -n TODO ~
[policy:agent-guard/broad_scan] DENIED: A scan rooted at the home directory or ~/Library reaches every app-data entry. Scope the scan to a project path.
```

Project-scoped searches such as `rg -n TODO src` [pass without output](docs/setup.md#example-decisions).

## Use credentials without printing them

The guard [blocks credential reads, environment dumps and recursive searches that select credential files or walk credential directories](docs/setup.md#how-the-guard-decides). Clients can still use credential files through modelled options such as `ssh -i`. The guard does not control what the client does with the file's contents. A client's credential directory that the guard does not know can be [declared](docs/setup.md#declare-credential-directories) to get the same protection.

## Fail closed

A check that errors or times out [blocks the tool call](docs/setup.md#how-the-guard-decides). A passing check leaves the runtime's permission rules in force.

## Get started

Requires Apple Silicon macOS and Homebrew. [Install Agent Guard and register its hook](docs/setup.md) for Claude Code, Codex or Pi. For Antigravity CLI, [call the guard from a hook](docs/setup.md#call-from-an-antigravity-cli-hook).

## Limits

The guard is a text preflight check, not a sandbox. Together with the runtime's sandbox, it is meant to stop mistakes, accidental exposure and commonly injected instructions; by design it does not try to contain an agent that deliberately works around it. It denies only the protected targets and secret output it recognizes, so a program it does not know or shell syntax it does not model passes. It only sees [calls that reach a registered hook](docs/setup.md#known-limits). Use [operating system read restrictions](docs/setup.md#operating-system-read-restrictions) for reads a script chooses at runtime.

## Contributing

Contributors [build, test and release the Rust implementation](docs/development.md) from a source checkout.

## License

Agent Guard is available under the [MIT license](LICENSE).
