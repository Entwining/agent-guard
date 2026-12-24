# Unreleased

When Agent Guard refuses a command that dumps environment variables, the alternative it names for listing variable names now works under both Bash and zsh. The previous one, `compgen -e`, exists only in Bash and failed in runtimes that run commands under zsh.
