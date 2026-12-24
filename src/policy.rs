use crate::{
    Advice, CheckError, CheckErrorKind, Coverage, CoverageGap, DenialRule, EffectRecord,
    EffectSource, Evaluation, Outcome, Reason, Recovery, RecoveryStep, Refusal,
    adapters::{self, Consumer, Operation},
    filesystem::{self, Probe, Protection},
    limits::MAX_INPUT_BYTES,
    record::{Effect, Via, Walk},
    shell,
    targets::Target,
};

mod claude_git;
mod declaration;
mod inspection;
mod messages;
pub(crate) use messages::refusal_message;

/// Consumer and host facts. Task intent and agent continuations are not guard inputs.
pub struct Context {
    pub consumer: Consumer,
    pub home: String,
    pub user: Option<String>,
    pub config_dirs: Vec<crate::record::ConfigDir>,
    pub workflow_rules: Vec<crate::workflow::Rule>,
    pub claude_sandbox_git: bool,
    /// Absolute directories the consumer declares as credential
    /// directories; they only add protection.
    pub credential_dirs: Vec<String>,
    /// The absolute paths whose change would change the consumer's
    /// declaration, which agents may not change.
    pub declaration_paths: Vec<String>,
    pub cwd: String,
    pub zsh_executor: bool,
    pub shell_observation_entries: std::cell::Cell<usize>,
}

impl Context {
    fn host(&self) -> crate::record::HostFacts<'_> {
        crate::record::HostFacts {
            home: &self.home,
            user: self.user.as_deref(),
            config_dirs: &self.config_dirs,
        }
    }
}

pub struct Event<'a> {
    pub bytes: &'a [u8],
    pub context: &'a Context,
    pub probe: &'a mut dyn Probe,
}

pub fn evaluate(event: Event<'_>) -> Result<Evaluation, CheckError> {
    evaluate_with_catalog_loader(
        event,
        filesystem::FirmlinkTable::load,
        None,
        adapters::Protocol::Tool,
    )
}

pub fn evaluate_with_deadline(
    event: Event<'_>,
    deadline: std::time::Instant,
) -> Result<Evaluation, CheckError> {
    evaluate_with_catalog_loader(
        event,
        filesystem::FirmlinkTable::load,
        Some(deadline),
        adapters::Protocol::Tool,
    )
}

pub(crate) fn evaluate_native(
    event: Event<'_>,
    deadline: std::time::Instant,
) -> Result<Evaluation, CheckError> {
    if event.bytes.len() > MAX_INPUT_BYTES {
        return Ok(native_refusal(Refusal::InputByteLimit));
    }
    match evaluate_with_catalog_loader(
        event,
        filesystem::FirmlinkTable::load,
        Some(deadline),
        adapters::Protocol::Native,
    ) {
        Err(CheckError {
            kind: CheckErrorKind::ResourceLimit,
        }) => Ok(native_refusal(Refusal::NestingLimit)),
        Err(CheckError {
            kind: CheckErrorKind::RelativeCwd,
        }) => Ok(native_refusal(Refusal::AbsoluteCwdRequired)),
        Err(CheckError {
            kind: CheckErrorKind::InvalidEncoding,
        }) => Ok(native_refusal(Refusal::InvalidEncoding)),
        result => result,
    }
}

fn native_refusal(cause: Refusal) -> Evaluation {
    Evaluation {
        outcome: Outcome::Refused(cause),
        coverage: Coverage::SupportedPreflight,
        effects: Vec::new(),
    }
}

/// Typed host metadata for isolated evaluations; hook request input has no catalog field.
pub fn evaluate_with_catalog(
    event: Event<'_>,
    catalog: filesystem::FirmlinkTable,
) -> Result<Evaluation, CheckError> {
    evaluate_with_catalog_loader(event, || Ok(catalog), None, adapters::Protocol::Tool)
}

fn evaluate_with_catalog_loader(
    event: Event<'_>,
    load: impl FnOnce() -> Result<filesystem::FirmlinkTable, CheckError>,
    deadline: Option<std::time::Instant>,
    protocol: adapters::Protocol,
) -> Result<Evaluation, CheckError> {
    crate::check_deadline(deadline)?;
    let Event {
        bytes,
        context,
        probe,
    } = event;
    if bytes.len() > MAX_INPUT_BYTES {
        return Err(CheckError {
            kind: CheckErrorKind::ResourceLimit,
        });
    }
    let decoded = adapters::decode_protocol(context.consumer, bytes, &context.cwd, protocol)?;
    crate::check_deadline(deadline)?;
    if let Operation::Outside(tool) = &decoded.operation {
        return Ok(Evaluation {
            outcome: Outcome::CoverageInsufficient {
                cause: CoverageGap::OutsideObservedTool { tool: tool.clone() },
            },
            coverage: Coverage::OutsideObservedToolCoverage { tool: tool.clone() },
            effects: Vec::new(),
        });
    }
    let catalog = load()?;
    let (declared, relied) = inspect(
        context,
        &mut *probe,
        &catalog,
        deadline,
        &decoded,
        &context.credential_dirs,
        &context.declaration_paths,
    )?;
    // A declaration only adds protection, so a call let through after a
    // decision relied on a declared directory must also pass the built-in
    // catalog alone.
    if relied && !matches!(declared.outcome, Outcome::ProtectedDenial { .. }) {
        let (builtin, _) = inspect(context, probe, &catalog, deadline, &decoded, &[], &[])?;
        if matches!(builtin.outcome, Outcome::ProtectedDenial { .. }) {
            return Ok(builtin);
        }
    }
    Ok(declared)
}

/// Inspects the operation with the declared directories and the declaration's
/// paths, and reports whether a decision relied on a declared directory.
fn inspect(
    context: &Context,
    probe: &mut dyn Probe,
    catalog: &filesystem::FirmlinkTable,
    deadline: Option<std::time::Instant>,
    decoded: &adapters::CanonicalEvent,
    credential_dirs: &[String],
    declaration_paths: &[String],
) -> Result<(Evaluation, bool), CheckError> {
    let mut inspection = Inspection {
        context,
        declaration_paths,
        probe,
        resolver: filesystem::Resolver::with_deadline(
            &context.home,
            catalog,
            deadline,
            &context.config_dirs,
            credential_dirs,
        ),
        gaps: Vec::new(),
        denial: None,
        appdata_reason: None,
        broad_trigger: None,
        session_kill_trigger: None,
        workflow_trigger: None,
        claude_git: None,
        advice: Vec::new(),
        effects: Vec::new(),
        #[cfg(test)]
        source_entries: 0,
        #[cfg(test)]
        broad_root_queries: 0,
        deadline,
    };
    match inspect_operation(&mut inspection, decoded) {
        // Inspection stopped with an unchecked remainder; earlier findings stand.
        Err(CheckError {
            kind: CheckErrorKind::InspectionBudget,
        }) => inspection.gaps.push(CoverageGap::InspectionBudget),
        result => result?,
    }
    crate::check_deadline(deadline)?;
    let relied = inspection.resolver.relied_on_declared();
    Ok((finish_inspection(inspection, &decoded.cwd), relied))
}

struct Inspection<'a> {
    context: &'a Context,
    /// The paths whose change would change the consumer's declaration.
    declaration_paths: &'a [String],
    probe: &'a mut dyn Probe,
    resolver: filesystem::Resolver<'a>,
    gaps: Vec<CoverageGap>,
    denial: Option<Reason>,
    /// The App Data rule and the path that first reached it.
    appdata_reason: Option<(DenialRule, String)>,
    broad_trigger: Option<String>,
    session_kill_trigger: Option<String>,
    workflow_trigger: Option<String>,
    claude_git: Option<claude_git::Check>,
    advice: Vec<Advice>,
    effects: Vec<EffectRecord>,
    #[cfg(test)]
    source_entries: usize,
    #[cfg(test)]
    broad_root_queries: usize,
    deadline: Option<std::time::Instant>,
}

impl Inspection<'_> {
    fn apply_workflows(
        &mut self,
        command: &shell::CommandRecord,
        effects: &mut crate::targets::Effects,
        program: impl FnOnce() -> Option<String>,
    ) {
        if let Some(git) = &mut self.claude_git {
            git.observe(command, effects);
        }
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
        if let Some(name) = effects.workflow.take() {
            self.effect(EffectRecord::Workflow);
            self.workflow_trigger.get_or_insert(name);
        }
    }
}

fn recovery(context: &Context, cwd: &str, effect: &str) -> Recovery {
    let mut excluded_scope = vec![
        format!("{}/Library", context.home),
        format!("{}/.ssh", context.home),
        "protected environment-file and credential-file contents".into(),
    ];
    let description = if effect.starts_with("broad recursive") {
        excluded_scope.insert(0, format!("HOME {} outside a separately verified public scope; a whole-HOME task remains incomplete", context.home));
        "The agent must select an explicit public root outside the excluded HOME scope and recheck its operation through the same consumer. A narrowed result does not complete the whole-HOME task."
    } else if effect == "extract protected environment dump" {
        excluded_scope = vec![
            "process environment dump".into(),
            "protected variable values".into(),
        ];
        "Ask the owner to inspect the needed setting without returning protected values, or select an explicit non-secret variable and recheck."
    } else {
        "Select an explicit public target or names-only operation outside the excluded scope, then recheck through the same consumer. The agent owns the continuation and its task equivalence."
    };
    Recovery {
        next_step: RecoveryStep::OwnerAction {
            description: description.into(),
        },
        preserved_scope: vec![format!("requested cwd: {cwd}")],
        excluded_scope,
        automatic_application_supported: false,
    }
}

fn inspect_operation(
    inspection: &mut Inspection<'_>,
    decoded: &adapters::CanonicalEvent,
) -> Result<(), CheckError> {
    match &decoded.operation {
        Operation::Read(path) | Operation::Write(path) => inspection.target(
            &Target::new(
                adapters::opened_path(
                    inspection.context.consumer,
                    path,
                    &decoded.cwd,
                    &inspection.context.home,
                ),
                if matches!(decoded.operation, Operation::Write(_)) {
                    Effect::Write
                } else {
                    Effect::Read
                },
                Walk::None,
                Via::Tool,
            ),
            &decoded.cwd,
            EffectSource::Operand,
        )?,
        Operation::Search { root, globs } => {
            // Without a path Claude Code hands its working directory to
            // ripgrep unresolved, so the kernel resolves its spelling.
            let root = if root.is_empty() {
                filesystem::absolute_input(&decoded.cwd, &decoded.cwd, &inspection.context.home)
            } else {
                adapters::opened_path(
                    inspection.context.consumer,
                    root,
                    &decoded.cwd,
                    &inspection.context.home,
                )
            };
            let positive: Vec<_> = globs
                .iter()
                .filter(|glob| !glob.is_empty() && !glob.starts_with('!'))
                .collect();
            let mut target = Target::new(root.clone(), Effect::Read, Walk::Visible, Via::Tool);
            target.search = true;
            target.bounds = filesystem::filter_bounds(positive.iter().map(|glob| glob.as_str()));
            inspection.target(&target, &decoded.cwd, EffectSource::Operand)?;
            for glob in positive {
                let mut target = Target::new(
                    filesystem::grep_pattern(&root, glob),
                    Effect::Read,
                    Walk::None,
                    Via::Filter,
                );
                target.glob = true;
                inspection.target(&target, &decoded.cwd, EffectSource::Operand)?;
            }
        }
        Operation::Shell(source) => {
            shell::check_nesting(source)?;
            if inspection.context.claude_sandbox_git
                && inspection.context.consumer == Consumer::Claude
                && decoded.claude_requests_sandbox()
            {
                inspection.claude_git = Some(claude_git::Check::default());
            }
            inspection.shell(source, &decoded.cwd, 0, true)?;
        }
        Operation::Outside(_) => unreachable!(),
    }
    Ok(())
}

fn finish_inspection(mut inspection: Inspection<'_>, cwd: &str) -> Evaluation {
    let context = inspection.context;
    let coverage = if inspection.gaps.is_empty() {
        Coverage::SupportedPreflight
    } else {
        Coverage::LimitedPreflight(inspection.gaps.clone())
    };
    prioritize_protection(&mut inspection);
    if inspection.denial.is_none()
        && let Some(reason) = inspection
            .claude_git
            .take()
            .and_then(claude_git::Check::denial)
    {
        inspection.effect(EffectRecord::SandboxedGitWrite);
        inspection.denial = Some(reason);
    }
    if let Some(reason) = inspection.denial {
        let recovery = recovery(context, cwd, &reason.effect);
        return Evaluation {
            outcome: Outcome::ProtectedDenial { reason, recovery },
            coverage,
            effects: inspection.effects,
        };
    }
    // A part the guard cannot model is not evidence of a protected access:
    // only a recognized protected effect denies, and checker faults block
    // before this point.
    if let Some(cause) = inspection.gaps.first() {
        return Evaluation {
            outcome: Outcome::CoverageInsufficient {
                cause: cause.clone(),
            },
            coverage,
            effects: inspection.effects,
        };
    }
    let outcome = if inspection.advice.is_empty() {
        Outcome::NoObjection
    } else {
        Outcome::SoftAdvice(inspection.advice)
    };
    Evaluation {
        outcome,
        coverage,
        effects: inspection.effects,
    }
}

fn prioritize_protection(inspection: &mut Inspection<'_>) {
    let context = inspection.context;
    let appdata = inspection.effects.iter().find(|effect| {
        matches!(
            effect,
            EffectRecord::ProtectedTarget {
                protection: Protection::AppData,
                ..
            }
        )
    });
    if let Some(EffectRecord::ProtectedTarget { write, source, .. }) = appdata {
        inspection.denial = Some(Reason {
            effect: match source {
                EffectSource::Cwd => "protected cwd: read protected App Data".into(),
                _ if *write => {
                    "write protected location; read protected App Data is excluded".into()
                }
                _ => "read protected App Data".into(),
            },
            rule: inspection
                .appdata_reason
                .as_ref()
                .map_or(DenialRule::AppData, |(rule, _)| *rule),
            trigger: inspection
                .appdata_reason
                .as_ref()
                .map(|(_, trigger)| trigger.clone()),
        });
    } else if inspection.effects.contains(&EffectRecord::BroadRoot) {
        inspection.denial = Some(Reason {
            effect: format!(
                "broad recursive root reaches protected locations; HOME {} is excluded",
                context.home
            ),
            rule: DenialRule::Broad,
            trigger: inspection.broad_trigger.clone(),
        });
    } else if inspection.denial.is_none() {
        // Rex and local rules must not obscure a protected read in the same call.
        inspection.denial = inspection
            .session_kill_trigger
            .take()
            .map(|block| Reason {
                effect: "end the whole Rex session that holds a block".into(),
                rule: DenialRule::SessionKillByBlockId,
                trigger: Some(block),
            })
            .or_else(|| {
                inspection.workflow_trigger.take().map(|name| Reason {
                    effect: "run a command excluded by a local workflow rule".into(),
                    rule: DenialRule::Workflow,
                    trigger: Some(name),
                })
            });
    }
}

#[cfg(test)]
mod tests;
