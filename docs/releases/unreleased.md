# Unreleased

You can now refuse commands across runtimes with an optional `agent-guard/rules.json` in your configuration directory. Validate a candidate with `agent-guard --check-rules < candidate.json` before installing it. An unreadable or invalid file blocks calls until you repair or remove it. Agents cannot change the file through the operations the guard checks.

Shell hooks can opt into `--record` with an append descriptor on fd 3 to count decisions and coverage gaps without logging commands, paths or values. Existing registrations keep recording off.

Every policy and coverage refusal now asks the agent to tell you what it skipped and why if the refusal leaves work undone. Reason markers are unchanged. Tools that match refusals by their wording need the new text.

Five refusals also name a command the agent can run instead.

- A refused read inside another app's container (`app_data`) names the commands that touch only the named path: `cat`, `grep`, the runtime's file-read tool and `ls -ld`. The previous text said to name one file by its literal path, yet `ls` without `-d` and `rg` are refused even then, so agents that followed it were refused again.
- A refused environment dump (`variable_dump`) names `printenv <NAME>` for one variable that is not a credential, and says that filtering the dump does not make it permitted. Its alternative for listing variable names now works under both Bash and zsh; the previous one, `compgen -e`, exists only in Bash and failed in runtimes that run commands under zsh.
- A refused print of a credential variable (`credential_variable`) names a test that the variable is set, `[ -n "$NAME" ] && echo set`, before asking the user.
- A refused credential or environment file read (`credential_file`) opens with the rule, to get the one fact needed from the program that owns the file, names `aws configure get region` beside `npm config get registry`, and names `test -f <file>` for whether the file exists.
- A refused search of a directory that holds a credential store (`credential_store`) says that no file-name filter narrows a search that reaches a credential directory, such as one listed in your credential directory declaration, and to name the subdirectories instead. The previous text offered a file-name filter even to a search that already had one, so agents that followed it were refused again.

`openssl x509 -in <file>` is now permitted on a file whose name is protected, such as `cert.pem`, because it prints the certificate's fields and never a key stored beside it. Other `openssl` commands, and a redirect or pipe of the same file, are still refused.

The setup guide gains a paragraph to add to the instructions your runtimes load in every session, so an agent knows these alternatives before its first refused call.
