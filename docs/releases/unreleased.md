# Unreleased

A `credential_store` refusal now says to list the store's directory with `ls` and name the files to read or search, and warns that a filter such as `*.json` still selects a store file such as `auth.json` while an exclusion such as `-g '!auth.json'` does not narrow the search. Which calls are refused or permitted is unchanged.
