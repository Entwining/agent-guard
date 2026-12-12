# Unreleased

Maskey's `mk run --mask-env <file>` is now read as an option that names an env file `mk` loads itself, so the command after `--` is checked: `mk run --mask-env .env -- cat .env` is refused like `mk run github -- cat .env`, and `mk run --mask-env .env -- npm test` is permitted without a coverage gap. Earlier releases left `mk` an unknown program for any call with `--mask-env` and permitted the launched command unchecked. `--mask-env` may stand without selectors and may repeat, and `--mask-env=<file>` works the same way.
