//! Preflight evaluation for the native guard; operating system confinement belongs to the consumer.

#![cfg_attr(not(test), deny(clippy::unwrap_used))]
// Protocol output is framed by the consumer adapter; a stray print would change the wire.
#![cfg_attr(
    not(test),
    deny(clippy::print_stdout, clippy::print_stderr, clippy::dbg_macro)
)]

use std::fmt;

pub mod adapters;
pub mod entry;
pub mod filesystem;
pub mod limits;
mod options;
mod policy;
pub mod record;
pub mod shell;
mod targets;
mod workflow;

pub use policy::{Context, Event, evaluate, evaluate_with_catalog, evaluate_with_deadline};

pub(crate) fn check_deadline(deadline: Option<std::time::Instant>) -> Result<(), CheckError> {
    if deadline.is_some_and(|deadline| std::time::Instant::now() >= deadline) {
        Err(CheckError {
            kind: CheckErrorKind::Deadline,
        })
    } else {
        Ok(())
    }
}

/// A completed preflight decision retains coverage independently of whether the call proceeds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evaluation {
    pub outcome: Outcome,
    pub coverage: Coverage,
    pub effects: Vec<EffectRecord>,
}

/// Static effects identified by their owner; these are not completed I/O receipts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EffectRecord {
    ProtectedTarget {
        protection: filesystem::Protection,
        write: bool,
        source: EffectSource,
    },
    BroadRoot,
    DeclarationChange,
    BareStashRestore,
    SandboxedGitWrite,
    SessionKillByBlockId,
    Workflow,
    EnvironmentDump,
    CredentialVariable,
    HostingToken,
    Keychain,
    StoredSecret,
    NetworkTrace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectSource {
    Operand,
    Nested,
    Cwd,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    NoObjection,
    SoftAdvice(Vec<Advice>),
    ProtectedDenial {
        reason: Reason,
        recovery: Recovery,
    },
    /// Inspection was incomplete and the call proceeds.
    CoverageInsufficient {
        cause: CoverageGap,
    },
    Refused(Refusal),
}

/// A native entry refusal: the event cannot be inspected, so the call is blocked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    InputByteLimit,
    NestingLimit,
    AbsoluteCwdRequired,
    InvalidEncoding,
}

impl Refusal {
    pub const fn id(&self) -> &'static str {
        match self {
            Self::InputByteLimit => "input_byte_limit",
            Self::NestingLimit => "nesting_limit",
            Self::AbsoluteCwdRequired => "absolute_cwd_required",
            Self::InvalidEncoding => "invalid_encoding",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Advice {
    RgReplace,
    RgInclude,
    RgBre,
}

impl Advice {
    pub fn message(&self) -> &'static str {
        match self {
            Self::RgReplace => {
                "rg -r means --replace. Drop -r; use -n for line numbers, or spell --replace VALUE for an intentional replacement."
            }
            Self::RgInclude => {
                "rg has no --include flag. Filter files with -g GLOB (for example -g '*.ts') or a type filter such as -t ts."
            }
            Self::RgBre => {
                "rg regex is not grep BRE: a\\|b matches a literal pipe. Write alternation as a|b; for a literal pipe, use [|] or -F."
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reason {
    pub effect: String,
    pub rule: DenialRule,
    /// The path, program or argument the rule matched, named in the denial so
    /// the agent knows which word to change.
    pub trigger: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DenialRule {
    ResourceChange,
    Declaration,
    BareStashRestore,
    SplitGitWrite,
    KeepGitContext,
    SessionKillByBlockId,
    Workflow,
    AppData,
    Broad,
    File,
    ShellPattern,
    SearchFilter,
    Store,
    HiddenSearch,
    Dump,
    ProcessEnvironment,
    Variable,
    Token,
    Keychain,
    StoredSecret,
    Trace,
    Upload,
    Ssh,
    SshWrite,
    GrepSsh,
}

/// Reason IDs name the checked condition in each blocking reason's marker;
/// `docs/setup.md` lists them with their stability rules, so never reuse or
/// rename one when only the wording changes.
impl DenialRule {
    pub const fn id(self) -> &'static str {
        match self {
            Self::ResourceChange => "resource_change",
            Self::Declaration => "declaration_change",
            Self::BareStashRestore => "bare_stash_restore",
            Self::SplitGitWrite => "split_git_write",
            Self::KeepGitContext => "keep_git_context",
            Self::Workflow => "workflow",
            Self::SessionKillByBlockId => "session_kill_by_block_id",
            Self::AppData => "app_data",
            Self::Broad => "broad_scan",
            Self::File => "credential_file",
            Self::ShellPattern => "shell_pattern",
            Self::SearchFilter => "search_filter",
            Self::Store => "credential_store",
            Self::HiddenSearch => "hidden_search",
            Self::Dump => "variable_dump",
            Self::ProcessEnvironment => "process_environment",
            Self::Variable => "credential_variable",
            Self::Token => "git_hosting_token",
            Self::Keychain => "keychain",
            Self::StoredSecret => "stored_secret",
            Self::Trace => "curl_trace",
            Self::Upload => "credential_upload",
            Self::Ssh => "ssh_private",
            Self::SshWrite => "ssh_private_write",
            Self::GrepSsh => "grep_ssh_private",
        }
    }
}

/// Event scope survives rendering; choosing and proving a continuation belongs to the agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recovery {
    pub next_step: RecoveryStep,
    pub preserved_scope: Vec<String>,
    pub excluded_scope: Vec<String>,
    pub automatic_application_supported: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoveryStep {
    RecheckOperation {
        description: String,
    },
    OwnerAction {
        description: String,
    },
    StructuredOperation {
        tool: String,
        input: serde_json::Value,
        cwd: String,
        description: String,
    },
}

/// Supported means supported preflight observation, never arbitrary-code confinement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Coverage {
    SupportedPreflight,
    LimitedPreflight(Vec<CoverageGap>),
    OutsideObservedToolCoverage { tool: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoverageGap {
    InodeAlias,
    UnknownProgram { program: String },
    UnresolvedTarget,
    UnsupportedShellSyntax,
    ExecutorDivergence,
    OutsideObservedTool { tool: String },
    IdentityBound,
    InspectionBudget,
    InterpreterChosenRead,
    UnsupportedDialectConstruct,
}

impl CoverageGap {
    pub const fn id(&self) -> &'static str {
        match self {
            Self::InodeAlias => "inode_alias",
            Self::UnknownProgram { .. } => "unknown_program",
            Self::UnresolvedTarget => "unresolved_target",
            Self::UnsupportedShellSyntax => "unsupported_shell_syntax",
            // The executor set only selects which name the gap carries.
            Self::ExecutorDivergence | Self::UnsupportedDialectConstruct => "executor_divergence",
            Self::OutsideObservedTool { .. } => "outside_observed_tool",
            Self::IdentityBound => "identity_bound",
            Self::InspectionBudget => "inspection_budget",
            Self::InterpreterChosenRead => "interpreter_chosen_read",
        }
    }
}

/// Entry owners must block on this error; it is not a completed no-objection decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckError {
    pub kind: CheckErrorKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckErrorKind {
    RelativeCwd,
    InvalidEncoding,
    MalformedInput,
    InputFailure,
    GuardFault,
    ProbeFault,
    /// The consumer's credential directory declaration exists but cannot be
    /// read as a list of absolute or HOME-relative directories.
    DeclarationFault,
    RulesFault,
    ResourceLimit,
    /// Policy turns this into an inspection-budget gap before rendering.
    InspectionBudget,
    Deadline,
}

impl CheckErrorKind {
    /// A kind that shares its condition with a coverage refusal shares its ID.
    pub const fn id(self) -> &'static str {
        match self {
            Self::RelativeCwd => "absolute_cwd_required",
            Self::InvalidEncoding => "invalid_encoding",
            Self::MalformedInput => "malformed_input",
            Self::InputFailure => "input_failure",
            Self::GuardFault => "guard_fault",
            Self::ProbeFault => "probe_fault",
            Self::RulesFault => "rules_fault",
            Self::DeclarationFault => "declaration_fault",
            Self::ResourceLimit => "resource_limit",
            Self::InspectionBudget => "inspection_budget",
            Self::Deadline => "deadline",
        }
    }
}

impl CheckError {
    pub(crate) fn consumer_message(self) -> &'static str {
        match self.kind {
            CheckErrorKind::Deadline => {
                "The agent guard could not complete this check before its deadline, so the call is blocked. Split the work into smaller calls naming explicit public targets, then recheck each call."
            }
            CheckErrorKind::ResourceLimit => {
                "The agent guard could not complete this check within its resource limit, so the call is blocked. Split the work into smaller calls naming explicit public targets, then recheck each call."
            }
            CheckErrorKind::RelativeCwd => {
                "The agent guard could not complete this check, so the call is blocked. Supply an absolute cwd in the event, then recheck the call."
            }
            CheckErrorKind::RulesFault => {
                "Agent Guard could not read agent-guard/rules.json. Ask the user to validate the file with `agent-guard --check-rules < rules.json` or restore the previous file, then retry."
            }
            CheckErrorKind::DeclarationFault => {
                "The agent guard could not read its credential directory declaration, `agent-guard/credential-directories.json` in the user's configuration directory, so the call is blocked. Ask the user to make it a JSON array of directories below HOME or outside it, starting with `~/` or `/`, or to remove it, then recheck the call."
            }
            CheckErrorKind::InvalidEncoding
            | CheckErrorKind::MalformedInput
            | CheckErrorKind::InputFailure => {
                "The agent guard could not complete this check, so the call is blocked. Run `agent-guard --version`, then one call that reads a single public file. If that call is blocked too, or this call is blocked again when rechecked, report this message to the user, with the version if `agent-guard --version` ran, because the guard needs an update for this runtime's hook event."
            }
            _ => {
                "The agent guard could not complete this check, so the call is blocked. Run `agent-guard --version`, then one call that reads a single public file; if that call is blocked too, report this message to the user, with the version if `agent-guard --version` ran. Otherwise split the blocked call into smaller calls naming explicit public targets, then recheck each call; if a call naming a single target is still blocked, report that target and this message to the user and continue with work that does not need it."
            }
        }
    }
}

impl From<serde_json::Error> for CheckError {
    fn from(error: serde_json::Error) -> Self {
        let kind = match error.classify() {
            serde_json::error::Category::Io => CheckErrorKind::InputFailure,
            _ => CheckErrorKind::MalformedInput,
        };
        Self { kind }
    }
}

impl fmt::Display for CheckError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // JSON error messages can contain submitted values; render only the failure category.
        let message = match self.kind {
            CheckErrorKind::RelativeCwd => "event cwd is not absolute",
            CheckErrorKind::InvalidEncoding => "event input is not UTF-8",
            CheckErrorKind::MalformedInput => "invalid event input",
            CheckErrorKind::InputFailure => "event input could not be read",
            CheckErrorKind::GuardFault => "checker failed",
            CheckErrorKind::ProbeFault => "filesystem probe failed",
            CheckErrorKind::RulesFault => "workflow rules unreadable",
            CheckErrorKind::DeclarationFault => "credential directory declaration unreadable",
            CheckErrorKind::ResourceLimit => "checker resource limit exceeded",
            CheckErrorKind::InspectionBudget => "checker inspection budget exceeded",
            CheckErrorKind::Deadline => "checker deadline exceeded",
        };
        formatter.write_str(message)
    }
}

impl std::error::Error for CheckError {}
