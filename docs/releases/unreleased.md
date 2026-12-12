# Unreleased

`rg`, `ag`, `ack`, `fd` and `tree` with a help or version option, such as `rg --version`, `rg -h` or `fd -V`, are now permitted from the home directory instead of refused with `broad_scan`, because they print and exit without searching. For `rg`, `ag`, `ack` and `grep` the option counts only as the first argument, since a later one can be the value of an abbreviated long option; in any other position, as in `rg -e --help`, the call is still checked as a search.
