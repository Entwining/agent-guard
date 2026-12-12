# Unreleased

A `broad_scan` refusal now names ways to find where a program, package or file is without scanning the home directory: `command -v`, `brew --prefix`, `npm root -g`, `mdfind -name`, or a scan of one directory such as `~/Code` or `~/.config`. Which calls are refused or permitted is unchanged.
