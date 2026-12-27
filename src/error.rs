use std::path::PathBuf;

use thiserror::Error;

/// Every error that stops the program with exit code 2.
#[derive(Debug, Error)]
pub enum Error {
    #[error("{0}")]
    Usage(String),
    #[error("No harness was detected. Pass `--harness claude-code` or `--harness opencode`.")]
    HarnessNotDetected,
    #[error(
        "Several harnesses were detected. Pass `--harness claude-code` or `--harness opencode`."
    )]
    HarnessAmbiguous,
    #[error("The current folder cannot be read: {0}")]
    CurrentFolder(std::io::Error),
    #[error("The user policy cannot be located, because `HOME` is not set.")]
    HomeNotSet,
    #[error("No policy file was found. Create `{}`.", .0.display())]
    PolicyNotFound(PathBuf),
    #[error("Several policy files were found. Keep only one of them: {}", join(.0))]
    PolicyConflict(Vec<PathBuf>),
    #[error("The policy file `{}` cannot be read: {source}", path.display())]
    PolicyUnreadable {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("The policy file `{}` is not valid: {message}", path.display())]
    PolicyInvalid { path: PathBuf, message: String },
    #[error(
        "The policy file `{}` has format version {version}, but this program supports only version {supported}.",
        path.display()
    )]
    PolicyVersion {
        path: PathBuf,
        version: i64,
        supported: i64,
    },
    #[error("The policy file `{}` has no `{harness}` section.", path.display())]
    PolicyHarnessMissing {
        path: PathBuf,
        harness: &'static str,
    },
    #[error("The program `opencode` cannot be run: {0}")]
    OpenCodeNotRun(std::io::Error),
    #[error("OpenCode gave no model list within {seconds} seconds. {message}")]
    OpenCodeFailed { seconds: u64, message: String },
    #[error("The model list from OpenCode cannot be read: {0}")]
    OpenCodeAnswer(serde_json::Error),
}

impl Error {
    /// A stable name that callers can compare.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Usage(_) => "usage",
            Self::HarnessNotDetected => "harness_not_detected",
            Self::HarnessAmbiguous => "harness_ambiguous",
            Self::CurrentFolder(_) => "current_folder_unreadable",
            Self::HomeNotSet => "home_not_set",
            Self::PolicyNotFound(_) => "policy_not_found",
            Self::PolicyConflict(_) => "policy_conflict",
            Self::PolicyUnreadable { .. } => "policy_unreadable",
            Self::PolicyInvalid { .. } => "policy_invalid",
            Self::PolicyVersion { .. } => "policy_version_unsupported",
            Self::PolicyHarnessMissing { .. } => "policy_harness_missing",
            Self::OpenCodeNotRun(_) => "opencode_not_run",
            Self::OpenCodeFailed { .. } => "opencode_failed",
            Self::OpenCodeAnswer(_) => "opencode_answer_invalid",
        }
    }
}

fn join(paths: &[PathBuf]) -> String {
    let paths: Vec<_> = paths
        .iter()
        .map(|path| format!("`{}`", path.display()))
        .collect();
    paths.join(", ")
}
