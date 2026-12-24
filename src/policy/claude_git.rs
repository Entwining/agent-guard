use crate::{
    DenialRule, Reason,
    record::{Command, Direction},
    targets::Effects,
};

#[derive(Default)]
pub(super) struct Check {
    pub compound: bool,
    write: bool,
    keep_context: bool,
}

impl Check {
    pub(super) fn observe(&mut self, command: &Command, effects: &Effects) {
        if !command.in_tool_shell {
            self.compound = true;
            return;
        }
        let program = command.program.and_then(|i| command.argv[i].exact());
        let prefix = &command.argv[..command.program.unwrap_or(0)];
        let contextual = effects.git_context
            || program != Some("git")
            || prefix.iter().any(|word| {
                !matches!(
                    word.split_once('='),
                    Some(("LANG" | "TERM" | "NODE_ENV", _))
                )
            });
        self.write |= effects.git_write;
        self.keep_context |= program.is_some_and(crate::shell::changes_shell_state)
            || (effects.git_write
                && (contextual
                    || command.nested
                    || command.pipeline.is_some_and(|stage| stage.index > 0)
                    || command
                        .redirects
                        .iter()
                        .any(|r| r.direction != Direction::Out)));
        self.compound |= contextual
            || command.nested
            || command.redirects.iter().any(|redirect| {
                !(redirect.fd == 2
                    && redirect.duplicate
                    && redirect.direction == Direction::Out
                    && redirect.target == "1")
            });
    }

    pub(super) fn denial(self) -> Option<Reason> {
        if !self.write || !self.compound {
            return None;
        }
        Some(Reason {
            effect: "run a Git write that Claude Code may sandbox".into(),
            rule: if self.keep_context {
                DenialRule::KeepGitContext
            } else {
                DenialRule::SplitGitWrite
            },
            trigger: Some("git".into()),
        })
    }
}
