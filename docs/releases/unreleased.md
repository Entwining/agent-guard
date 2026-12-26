# Unreleased

Agent Guard now treats positional values displayed by `jq --args` and `--jsonargs` as data. For the `jq --args --` pipeline in Rexume's remote command guide, it checks the commands in a literal `sh -c` or `zsh -c` script. A fixture can mention a private key path, and a command that reads the key still triggers a refusal.
