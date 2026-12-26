use std::collections::BTreeMap;

use serde::Serialize;

use crate::effort::Effort;
use crate::harness::Harness;
use crate::policy::Size;

/// One model to dispatch, for one requested effort.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Choice {
    pub dispatch: String,
    pub provider: String,
    pub requested_effort: Effort,
    /// The effort level used, or `None` if the model runs at its default.
    pub effort: Option<String>,
    pub status: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Warning {
    pub code: &'static str,
    pub message: String,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct UnassignedFamily {
    pub name: String,
    pub message: String,
}

/// What the caller asked to leave out, as it was passed.
#[derive(Debug, Default, Serialize)]
pub struct Exclusions {
    pub providers: Vec<String>,
    pub models: Vec<String>,
}

/// The ranked options for every size and effort.
pub type Sizes = BTreeMap<Size, BTreeMap<Effort, Vec<Choice>>>;

#[derive(Debug, Serialize)]
pub struct Context {
    pub harness: Harness,
    pub policy: String,
    pub exclusions: Exclusions,
}

#[derive(Debug, Serialize)]
pub struct Resolved {
    #[serde(flatten)]
    pub context: Context,
    pub size: Size,
    pub effort: Effort,
    pub options: Vec<Choice>,
    pub warnings: Vec<Warning>,
}

#[derive(Debug, Serialize)]
pub struct Listed {
    #[serde(flatten)]
    pub context: Context,
    pub sizes: Sizes,
    pub unassigned_families: Vec<UnassignedFamily>,
    pub warnings: Vec<Warning>,
}

#[derive(Debug, Serialize)]
pub struct Failed {
    pub error: Failure,
}

#[derive(Debug, Serialize)]
pub struct Failure {
    pub code: &'static str,
    pub message: String,
}
