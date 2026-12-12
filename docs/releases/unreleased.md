# Unreleased

A `find` whose `-maxdepth` is `0` or `1` is now checked as a listing of its starting points rather than a walk, so `find / -maxdepth 0` and `find ~ -maxdepth 1 -name '*.md'` are permitted instead of refused with `broad_scan`. A deeper `-maxdepth`, one that is not a literal number, a listing of App Data, such as `find ~/Library/Containers -maxdepth 1`, and a shallow `find` whose names reach another command through `-exec`, `xargs`, a `read` loop or a command substitution, or which deletes them, are still refused.
