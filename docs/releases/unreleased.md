# Unreleased

The command that Maskey's `mk run` launches after `--` is now checked when `mk run` names a store with `--store`, so `mk run --store work github -- cat .env` is refused like `mk run github -- cat .env`; earlier releases permitted it. The same holds for `--store=work` and for a value glued to `--json`, as in `--json=true`.
