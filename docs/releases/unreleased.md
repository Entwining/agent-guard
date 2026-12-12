# Unreleased

Maskey's `mk run --mask-env <file>` is now read as an option that names an env file `mk` loads itself, so the command after `--` is checked: `mk run --mask-env .env -- cat .env` is refused like `mk run github -- cat .env`, and `mk run --mask-env .env -- npm test` is permitted without a coverage gap. Earlier releases left `mk` an unknown program for any call with `--mask-env` and permitted the launched command unchecked. `--mask-env` may stand without selectors and may repeat, and `--mask-env=<file>` works the same way.

A `credential_file` refusal now names Maskey's `mk env` for checking which keys an environment file sets, where a URL in it points, or what changed in it, for changing one of its fields and for settling a Git conflict in it, and `mk run --mask-env <file> -- <command>` for running a program that loads the file itself, instead of describing a tool that prints no values. Which calls are refused or permitted is unchanged.
