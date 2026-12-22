# Unreleased

Before upgrading, switch existing Homebrew hooks from `/opt/homebrew/bin/agent-guard` to `/opt/homebrew/opt/agent-guard/bin/agent-guard` so they can still run while Homebrew installs the new version. For [Codex](https://github.com/Entwining/agent-guard/blob/main/docs/setup.md#register-codex), update both `managed_dir` and `command`.
