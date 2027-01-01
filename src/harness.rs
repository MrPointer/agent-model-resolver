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

#[cfg(test)]
mod tests {
    use super::*;

    fn detect(flag: Option<Harness>, markers: &[&str]) -> Result<Harness, Error> {
        Harness::detect(flag, |name| markers.contains(&name).then(|| "1".into()))
    }

    #[test]
    fn the_only_marker_decides_the_harness() {
        assert_eq!(detect(None, &["CLAUDECODE"]).unwrap(), Harness::ClaudeCode);
        assert_eq!(detect(None, &["OPENCODE"]).unwrap(), Harness::OpenCode);
    }

    #[test]
    fn no_marker_or_several_markers_are_errors_that_name_the_flag() {
        for (markers, code) in [
            (&[][..], "harness_not_detected"),
            (&["CLAUDECODE", "OPENCODE"], "harness_ambiguous"),
        ] {
            let error = detect(None, markers).unwrap_err();
            assert_eq!(error.code(), code);
            assert!(error.to_string().contains("--harness"), "{error}");
        }
    }

    #[test]
    fn the_flag_wins_over_the_markers() {
        for markers in [&[][..], &["OPENCODE"], &["CLAUDECODE", "OPENCODE"]] {
            let harness = detect(Some(Harness::ClaudeCode), markers).unwrap();
            assert_eq!(harness, Harness::ClaudeCode);
        }
    }
}
