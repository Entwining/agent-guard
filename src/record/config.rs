/// Environment variables that move a client's credential store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigVariable {
    XdgConfigHome,
    GhConfigDir,
    GlabConfigDir,
    CargoHome,
    DockerConfig,
    Gnupghome,
    PiCodingAgentDir,
    CodexHome,
    ClaudeConfigDir,
    SnowflakeHome,
    DbtEngineProfilesDir,
    DbtProfilesDir,
    TwgConfigDir,
    SentryConfigDir,
    PupConfigDir,
}

impl ConfigVariable {
    pub const ALL: [Self; 15] = [
        Self::XdgConfigHome,
        Self::GhConfigDir,
        Self::GlabConfigDir,
        Self::CargoHome,
        Self::DockerConfig,
        Self::Gnupghome,
        Self::PiCodingAgentDir,
        Self::CodexHome,
        Self::ClaudeConfigDir,
        Self::SnowflakeHome,
        Self::DbtEngineProfilesDir,
        Self::DbtProfilesDir,
        Self::TwgConfigDir,
        Self::SentryConfigDir,
        Self::PupConfigDir,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::XdgConfigHome => "XDG_CONFIG_HOME",
            Self::GhConfigDir => "GH_CONFIG_DIR",
            Self::GlabConfigDir => "GLAB_CONFIG_DIR",
            Self::CargoHome => "CARGO_HOME",
            Self::DockerConfig => "DOCKER_CONFIG",
            Self::Gnupghome => "GNUPGHOME",
            Self::PiCodingAgentDir => "PI_CODING_AGENT_DIR",
            Self::CodexHome => "CODEX_HOME",
            Self::ClaudeConfigDir => "CLAUDE_CONFIG_DIR",
            Self::SnowflakeHome => "SNOWFLAKE_HOME",
            Self::DbtEngineProfilesDir => "DBT_ENGINE_PROFILES_DIR",
            Self::DbtProfilesDir => "DBT_PROFILES_DIR",
            Self::TwgConfigDir => "TWG_CONFIG_DIR",
            Self::SentryConfigDir => "SENTRY_CONFIG_DIR",
            Self::PupConfigDir => "PUP_CONFIG_DIR",
        }
    }
}

/// An absolute config-location value from the hook's own environment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigDir {
    pub variable: ConfigVariable,
    pub path: String,
}

#[derive(Clone, Copy)]
pub struct HostFacts<'a> {
    pub home: &'a str,
    pub user: Option<&'a str>,
    pub config_dirs: &'a [ConfigDir],
}
