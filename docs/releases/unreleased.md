# Unreleased

If Claude Code excludes plain Git commands from its sandbox, add [`--claude-sandbox-git`](https://github.com/Entwining/agent-guard/blob/main/docs/setup.md#avoid-partial-git-writes-in-claude-code) to its hook after upgrading to catch writes that could stop halfway on read-only files. Existing registrations keep their behavior. An unsandboxed request still goes through all other guard checks.
