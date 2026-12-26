use std::ffi::OsString;

use clap::ValueEnum;
use serde::Serialize;

use crate::error::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ValueEnum)]
pub enum Harness {
    #[serde(rename = "claude-code")]
    ClaudeCode,
    #[serde(rename = "opencode")]
    #[value(name = "opencode")]
    OpenCode,
}

impl Harness {
    pub fn name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::OpenCode => "opencode",
        }
    }

    /// The environment variable that the harness sets for the commands it runs.
    fn marker(self) -> &'static str {
        match self {
            Self::ClaudeCode => "CLAUDECODE",
            Self::OpenCode => "OPENCODE",
        }
    }

    /// The provider of every model, or `None` if the harness can use several providers.
    /// With several providers, names in the policy include the provider.
    pub fn only_provider(self) -> Option<&'static str> {
        match self {
            Self::ClaudeCode => Some("anthropic"),
            Self::OpenCode => None,
        }
    }

    /// Whether a dispatch accepts an exact model, and not only a family.
    pub fn accepts_pinned_models(self) -> bool {
        match self {
            Self::ClaudeCode => false,
            Self::OpenCode => true,
        }
    }

    /// The harness from the flag, or else the only one whose marker is set.
    pub fn detect(
        flag: Option<Self>,
        env: impl Fn(&str) -> Option<OsString>,
    ) -> Result<Self, Error> {
        if let Some(harness) = flag {
            return Ok(harness);
        }
        let is_set = |harness: &&Self| env(harness.marker()).is_some_and(|value| !value.is_empty());
        let mut found = Self::value_variants().iter().filter(is_set);
        match (found.next(), found.next()) {
            (Some(harness), None) => Ok(*harness),
            (None, _) => Err(Error::HarnessNotDetected),
            (Some(_), Some(_)) => Err(Error::HarnessAmbiguous),
        }
    }
}
