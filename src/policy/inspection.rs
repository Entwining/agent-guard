use super::{
    Inspection,
    messages::{SECRET_PRINT, TOKEN},
};
use crate::{
    Advice, CheckError, CheckErrorKind, CoverageGap, DenialRule, EffectRecord, EffectSource,
    Reason,
    filesystem::{self, Identity, Protection},
    record::{Effect, PipelineStage, Stdin, Via, Walk},
    shell,
    targets::{self, Target},
};

impl Inspection<'_> {
    /// Name bounds turn a hidden walk into reads of the files they select; an
    /// unbounded walk of an unprotected root names no protected file.
    fn narrowed_reads(
        &mut self,
        target: &Target,
        cwd: &str,
        source: EffectSource,
    ) -> Result<(), CheckError> {
        for read in target.narrowed.iter().flatten() {
            self.target(read, cwd, source)?;
        }
        Ok(())
    }
    pub(super) fn effect(&mut self, effect: EffectRecord) {
        if !self.effects.contains(&effect) {
            self.effects.push(effect);
        }
    }
    fn gap(&mut self, value: CoverageGap) {
        // A divergence between executors the consumer cannot run is an
        // unsupported construct, whichever shell the source names.
        let value = if value == CoverageGap::ExecutorDivergence && !self.context.zsh_executor {
            CoverageGap::UnsupportedDialectConstruct
        } else {
            value
        };
        if !self.gaps.contains(&value) {
            self.gaps.push(value);
        }
    }
    pub(super) fn target(
        &mut self,
        target: &Target,
        cwd: &str,
        source: EffectSource,
    ) -> Result<(), CheckError> {
        crate::check_deadline(self.deadline)?;
        // Before a relocation onto a protected name turns the role into metadata.
        let named = target;
        let mut target = target.clone();
        if let Some(destination) = &target.relocation_destination
            && self
                .resolver
                .relocation_keeps_protection(&target, destination, cwd, self.probe)?
        {
            target.effect = Effect::Meta;
        }
        // A denial names the path before link resolution, which rewrites it below.
        let written = target.unresolved.clone();
        // Broad traversal is independent of a narrower credential identity.
        // Decide a lexical root before probes, then check resolved aliases below.
        let broad_access = !matches!(target.via, Via::Items | Via::Filter | Via::Narrow)
            && (target.walk != Walk::None || target.glob)
            && (target.effect != Effect::Name || target.glob);
        let lexical_broad = if broad_access {
            #[cfg(test)]
            {
                self.broad_root_queries += 1;
            }
            Some((
                target.path.clone(),
                self.resolver
                    .broad(&target.pattern_path(), &self.context.home, target.glob)?,
            ))
        } else {
            None
        };
        if lexical_broad.as_ref().is_some_and(|(_, matched)| *matched) {
            self.broad_root(&written);
        }
        // A literal relative ~/ prefix stays anchored at cwd, including with a
        // runtime-derived suffix. Its link aliases still need normal resolution.
        let relative_tilde = target.unresolved.starts_with(&format!("{cwd}/~/"));
        let identity = if target.via == Via::Items {
            if !matches!(target.effect, Effect::Read | Effect::Change) {
                return Ok(());
            }
            let Some(kind) = self.resolver.credential(&target, &self.context.home)? else {
                return Ok(());
            };
            Identity::Protected(kind)
        } else if (target.expands || target.runtime_unknown)
            && !relative_tilde
            && filesystem::appdata_fragment(&target.path)
        {
            Identity::Protected(Protection::AppData)
        } else {
            self.resolver.target(&mut target, cwd, self.probe)?
        };
        self.declaration(named, &target, &written);
        match identity {
            Identity::Protected(kind) => {
                // A secret in a container keeps App Data's limits as well as
                // its own, so listing a container's `.ssh` stays refused.
                let kind = if kind != Protection::AppData
                    && !touches(&target, kind)
                    && self.resolver.in_appdata(&target, cwd)
                {
                    Protection::AppData
                } else {
                    kind
                };
                if touches(&target, kind) {
                    let rule = target_rule(&target, kind, &self.context.home, &mut self.resolver)?;
                    if kind == Protection::AppData {
                        self.appdata_reason
                            .get_or_insert_with(|| (rule, written.clone()));
                    }
                    self.effect(EffectRecord::ProtectedTarget {
                        protection: kind,
                        write: matches!(target.effect, Effect::Write | Effect::Change),
                        source,
                    });
                    self.denial.get_or_insert_with(|| Reason {
                        effect: if target.effect == Effect::Change {
                            format!("relocate protected {kind:?} content to an unprotected name")
                        } else if target.effect == Effect::Write {
                            format!("write protected location; {} is excluded", kind.effect())
                        } else {
                            kind.effect().to_owned()
                        },
                        rule,
                        trigger: Some(written.clone()),
                    });
                }
            }
            Identity::Bound => self.gap(CoverageGap::IdentityBound),
            Identity::InodeAlias => self.gap(CoverageGap::InodeAlias),
            Identity::InheritedInput => {
                self.gap(CoverageGap::UnresolvedTarget);
                if target.walk == Walk::Hidden && target.effect == Effect::Read {
                    self.narrowed_reads(&target, cwd, source)?;
                }
            }
            Identity::Public(path) => self.public_target(
                &target,
                &written,
                &path,
                lexical_broad.as_ref(),
                cwd,
                source,
            )?,
        }
        Ok(())
    }
    fn public_target(
        &mut self,
        target: &Target,
        written: &str,
        path: &str,
        lexical_broad: Option<&(String, bool)>,
        cwd: &str,
        source: EffectSource,
    ) -> Result<(), CheckError> {
        let resolved_home = match self.resolver.home(self.probe)? {
            Identity::Public(path) => path,
            Identity::Bound => {
                self.gap(CoverageGap::IdentityBound);
                return Ok(());
            }
            Identity::InodeAlias => {
                self.gap(CoverageGap::InodeAlias);
                return Ok(());
            }
            Identity::InheritedInput => {
                self.gap(CoverageGap::UnresolvedTarget);
                return Ok(());
            }
            Identity::Protected(_) => self.context.home.clone(),
        };
        let resolved_broad = if let Some((lexical_path, matched)) = lexical_broad
            && lexical_path == path
            && resolved_home == self.context.home
        {
            *matched
        } else if lexical_broad.is_some() {
            #[cfg(test)]
            {
                self.broad_root_queries += 1;
            }
            self.resolver
                .broad(&target.pattern_path(), &resolved_home, target.glob)?
        } else {
            false
        };
        if resolved_broad {
            self.broad_root(written);
        }
        if !resolved_broad
            && target.walk == Walk::Hidden
            && target.effect == Effect::Read
            && target.narrowed.is_some()
            && self
                .resolver
                .may_traverse(target, &resolved_home, self.probe)?
        {
            self.narrowed_reads(target, cwd, source)?;
        }
        Ok(())
    }
    /// The denial is decided after inspection, where App Data takes
    /// precedence over a broad root.
    fn broad_root(&mut self, written: &str) {
        self.broad_trigger.get_or_insert_with(|| written.to_owned());
        self.effect(EffectRecord::BroadRoot);
    }
    pub(super) fn shell(
        &mut self,
        source: &str,
        cwd: &str,
        depth: usize,
    ) -> Result<(), CheckError> {
        crate::check_deadline(self.deadline)?;
        if depth > crate::limits::MAX_NESTING {
            return Err(CheckError {
                kind: CheckErrorKind::ResourceLimit,
            });
        }
        let mut target = Target::new(cwd.to_owned(), Effect::Read, Walk::None, Via::Cwd);
        match self.resolver.target(&mut target, cwd, self.probe)? {
            Identity::Protected(kind) => {
                if kind == Protection::AppData {
                    self.appdata_reason
                        .get_or_insert_with(|| (DenialRule::AppData, cwd.to_owned()));
                }
                self.effect(EffectRecord::ProtectedTarget {
                    protection: kind,
                    write: false,
                    source: EffectSource::Cwd,
                });
                self.denial.get_or_insert_with(|| Reason {
                    effect: format!("protected cwd: {}", kind.effect()),
                    rule: if kind == Protection::AppData {
                        DenialRule::AppData
                    } else {
                        DenialRule::Ssh
                    },
                    trigger: Some(cwd.to_owned()),
                });
            }
            Identity::Bound => self.gap(CoverageGap::IdentityBound),
            Identity::InodeAlias => self.gap(CoverageGap::InodeAlias),
            Identity::InheritedInput => self.gap(CoverageGap::UnresolvedTarget),
            Identity::Public(_) => {}
        }
        self.context
            .shell_observation_entries
            .set(self.context.shell_observation_entries.get() + 1);
        let observation = shell::observe_with_deadline(
            source,
            self.context.host(),
            cwd,
            self.context.zsh_executor,
            self.deadline,
            // Only the call's own output reaches the tool result; code a
            // program runs prints wherever that program sends it.
            depth == 0,
        )?;
        #[cfg(test)]
        {
            self.source_entries += observation.source_entries;
        }
        for value in observation.gaps {
            self.gap(value);
        }
        let mut pipes = Pipes::default();
        for (command_index, command) in observation.script.commands.into_iter().enumerate() {
            crate::check_deadline(self.deadline)?;
            self.inspect_command(command_index, &command, &mut pipes, depth)?;
        }
        // A credential printed by a pipeline's last stage, or into a stage
        // that leaves no command record, reaches the output.
        if let Some((_, producer)) = pipes
            .credential_output
            .values()
            .find(|(consumed, _)| !consumed)
        {
            self.credential_variable(producer.clone());
        }
        Ok(())
    }
    fn credential_variable(&mut self, program: Option<String>) {
        self.effect(EffectRecord::CredentialVariable);
        self.denial.get_or_insert_with(|| Reason {
            effect: "extract protected credential variable".into(),
            rule: DenialRule::Variable,
            trigger: program,
        });
    }
    /// Denies a program whose own output can print a secret.
    fn secret_output(&mut self, effects: &targets::Effects, program: impl Fn() -> Option<String>) {
        if effects.token {
            self.effect(EffectRecord::HostingToken);
            self.denial.get_or_insert_with(|| Reason {
                effect: TOKEN.into(),
                rule: DenialRule::Token,
                trigger: program(),
            });
        }
        if effects.keychain {
            self.effect(EffectRecord::Keychain);
            self.denial.get_or_insert_with(|| Reason {
                effect: "extract a password from the macOS Keychain; run the authorized client that consumes it without printing it".into(),
                rule: DenialRule::Keychain,
                trigger: program(),
            });
        }
        if effects.stored_secret {
            self.effect(EffectRecord::StoredSecret);
            self.denial.get_or_insert_with(|| Reason {
                effect: SECRET_PRINT.into(),
                rule: DenialRule::StoredSecret,
                trigger: program(),
            });
        }
        if effects.process_environment {
            self.effect(EffectRecord::EnvironmentDump);
            self.denial.get_or_insert_with(|| Reason {
                effect: "print process environments".into(),
                rule: DenialRule::ProcessEnvironment,
                trigger: program(),
            });
        }
        if effects.trace {
            self.effect(EffectRecord::NetworkTrace);
            self.denial.get_or_insert_with(|| Reason {
                effect: "curl trace with a credential input".into(),
                rule: DenialRule::Trace,
                trigger: program(),
            });
        }
    }
    fn inspect_command(
        &mut self,
        command_index: usize,
        command: &shell::CommandRecord,
        pipes: &mut Pipes,
        depth: usize,
    ) -> Result<(), CheckError> {
        let cwd = &command.cwd;
        let mut effects = targets::infer(command, &command.shell_cwd, self.context.host());
        self.pipeline_content(command, &effects, pipes);
        for value in std::mem::take(&mut effects.gaps) {
            self.gap(value);
        }
        let program = || program_name(command);
        if effects.dump {
            self.effect(EffectRecord::EnvironmentDump);
            self.denial.get_or_insert_with(|| Reason {
                effect: "extract protected environment dump".into(),
                rule: DenialRule::Dump,
                trigger: program(),
            });
        }
        let mut stdout = command
            .redirects
            .iter()
            .filter(|redirect| redirect.fd == 1)
            .peekable();
        let stdout_redirected = stdout.peek().is_some();
        // zsh's MULTIOS writes to every redirection of standard output and to
        // the pipe as well, where bash keeps only the last; zsh also keeps
        // writing to the terminal after `1<`.
        let discarded = effects.variable_stdout_only
            && command.pipeline.is_none()
            && stdout_redirected
            && stdout.all(|redirect| {
                redirect.direction == crate::record::Direction::Out
                    && redirect.target == "/dev/null"
            });
        if effects.variable && !discarded {
            // The next stage decides whether a credential written to the pipe
            // is printed or consumed.
            match command.pipeline {
                Some(stage) if effects.variable_stdout_only && !stdout_redirected => {
                    pipes.credential_output.insert(stage, (false, program()));
                }
                _ => self.credential_variable(program()),
            }
        }
        self.secret_output(&effects, program);
        if effects.bare_stash_restore {
            self.effect(EffectRecord::BareStashRestore);
            self.denial.get_or_insert_with(|| Reason {
                effect: "restore the top entry of the shared Git stash list".into(),
                rule: DenialRule::BareStashRestore,
                trigger: program(),
            });
        }
        if let Some(block) = effects.session_kill_by_block_id.take() {
            self.effect(EffectRecord::SessionKillByBlockId);
            self.session_kill_trigger.get_or_insert(block);
        }
        // Advice has shared public wording and cannot override protection.
        for (applies, advice) in [
            (effects.replace_advice, Advice::RgReplace),
            (effects.include_advice, Advice::RgInclude),
            (effects.bre_advice, Advice::RgBre),
        ] {
            if applies && !self.advice.contains(&advice) {
                self.advice.push(advice);
            }
        }
        for mut target in effects.targets {
            target.command = Some(command_index);
            self.target(
                &target,
                cwd,
                if target.via == Via::Cwd {
                    EffectSource::Cwd
                } else if depth > 0 || command.nested {
                    EffectSource::Nested
                } else {
                    EffectSource::Operand
                },
            )?;
        }
        for code in effects.code {
            self.shell(&code, cwd, depth + 1)?;
        }
        Ok(())
    }
    fn pipeline_content(
        &mut self,
        command: &shell::CommandRecord,
        effects: &targets::Effects,
        pipes: &mut Pipes,
    ) {
        if let Some(stage) = command.pipeline {
            // Every alternative of the next stage must consume the credential.
            let producer = stage
                .index
                .checked_sub(1)
                .map(|index| PipelineStage { index, ..stage });
            if let Some((consumed, _)) =
                producer.and_then(|producer| pipes.credential_output.get_mut(&producer))
            {
                if command.stdin == Stdin::Stream && effects.credential_stdin {
                    *consumed = true;
                } else {
                    self.credential_variable(program_name(command));
                }
            }
        }
    }
}

/// Whether an access to a protected target reaches what its protection keeps.
fn touches(target: &Target, kind: Protection) -> bool {
    match kind {
        // One named path is a single App Data access the user accepts; a
        // listing, walk, glob or name built at run time can reach the whole
        // container.
        Protection::AppData => {
            let named_file = matches!(
                target.effect,
                Effect::Read | Effect::Write | Effect::Change | Effect::Use | Effect::Meta
            ) && target.walk == Walk::None
                && !target.glob
                && !target.expands
                && !target.runtime_unknown;
            !named_file && (target.effect != Effect::Name || target.glob)
        }
        // Names and metadata of keys print none of their contents.
        Protection::SshPrivate => {
            matches!(target.effect, Effect::Read | Effect::Write | Effect::Change)
        }
        _ => matches!(target.effect, Effect::Read | Effect::Change),
    }
}

fn target_rule(
    target: &Target,
    kind: Protection,
    home: &str,
    resolver: &mut filesystem::Resolver<'_>,
) -> Result<DenialRule, CheckError> {
    // Credential-content and SSH-scope refusals need distinct alternatives;
    // search scope must not be presented as an ordinary credential-file read.
    Ok(if kind == Protection::AppData {
        if !filesystem::appdata_reason(&target.path, home, target.glob)?
            && resolver.broad(&target.path, home, target.glob)?
        {
            DenialRule::Broad
        } else {
            DenialRule::AppData
        }
    } else if target.effect == Effect::Change {
        DenialRule::ResourceChange
    } else if target.effect == Effect::Write {
        DenialRule::SshWrite
    } else if target.effect == Effect::Read && resolver.reads_store(target, home) {
        DenialRule::Store
    } else if target.walk == Walk::Hidden
        && target.effect == Effect::Read
        // A recursive search of a credential file reads only that file, as
        // `grep -r x .npmrc` does, so it needs the file's alternatives.
        && (target.glob || !filesystem::names_secret_file(&target.path))
    {
        DenialRule::HiddenSearch
    } else if target.effect == Effect::Read && resolver.credential(target, home)?.is_some() {
        if target.sends {
            DenialRule::Upload
        } else {
            DenialRule::File
        }
    } else if target.via == Via::Narrow {
        // The bound reaches a credential only through the hidden directories
        // the walk descends, so the walk, not a named file, is refused.
        DenialRule::HiddenSearch
    } else if target.search {
        DenialRule::GrepSsh
    } else {
        DenialRule::Ssh
    })
}

/// What one shell source's pipeline stages leave for the stages after them.
#[derive(Default)]
struct Pipes {
    /// Stages that write a credential variable to the pipe, whether the next
    /// stage has consumed it, and the program that wrote it.
    credential_output: std::collections::BTreeMap<PipelineStage, (bool, Option<String>)>,
}

fn program_name(command: &shell::CommandRecord) -> Option<String> {
    command
        .argv
        .get(command.program.unwrap_or(0))
        .map(|word| word.text.clone())
}
