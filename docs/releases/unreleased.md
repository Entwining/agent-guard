# Unreleased

If you use Codex, add `onFailure = "block"` to your agent-guard hook in `/etc/codex/requirements.toml`, as the [setup guide](https://github.com/Entwining/agent-guard/blob/main/docs/setup.md#register-codex) now shows. It requires Codex 0.173.0 or later and blocks a Bash call when the guard cannot start, times out or exits unexpectedly. Until you add it, or on an older Codex, which ignores the setting, Codex runs such a call unchecked.
