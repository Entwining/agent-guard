# Unreleased

Antigravity CLI hooks can now check commands, reads, writes and edits with `agent-guard --runtime agy`. Your [hook must turn every result other than exit `0` into a denial](https://github.com/Entwining/agent-guard/blob/main/docs/setup.md#call-from-an-antigravity-cli-hook) because Antigravity ignores hook failures. Existing registrations need no change.
