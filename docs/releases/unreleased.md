# Unreleased

A search such as `rg -g '*config*' TODO notes.txt` can now search an existing public file without the guard looking for credentials below it. Directories and unresolved roots in the same search still get checked.

When a filter can select a credential or environment file, the refusal now uses `search_filter` and explains how to list names first. A direct read still uses `credential_file`.

For a computed App Data path, the refusal now explains how to look up the name separately and then request one file by its literal path.
