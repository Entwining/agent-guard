# Unreleased

`rg TODO tests/*.*` now passes under a public project root. Default Bash and zsh skip `.env` but can still select visible keys such as `local.key`. Ripgrep's `-g '*.*'` on a directory stays blocked because it can select hidden files.

The guard now blocks reads through unquoted filters such as `rg -g*.env TODO docs` and through listings piped to readers, such as `rg --files -g '*.*' docs | xargs rg TODO`. Listing names alone still passes.

Bash can pass an unmatched pattern to Git, which matches hidden paths. The guard still blocks `git diff -- tests/*.*` and now blocks `git show HEAD -- tests/*.npmrc` as it does for the quoted pathspec.

For a command such as `cat .cargo/*.toml`, the guard now reports a possible credential match as `shell_pattern` and suggests listing names with `ls -d --`. If you count these refusals under `credential_file`, include the new ID in your reports. Search filters keep `search_filter`.

A direct credential read takes priority over `shell_pattern` and `search_filter`. Recursive reads such as `grep -rn TODO certs/*.pem` keep `hidden_search` and now explain how to list matches. Match reason markers in tools that parse refusals because the wording has changed.

When replaying a Codex batch, the denial report uses the recorded path to distinguish commands that share a reason ID.
