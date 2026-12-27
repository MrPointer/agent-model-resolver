use clap::ValueEnum;

use super::{Catalog, Model, Name};
use crate::effort::Effort;
use crate::harness::Harness;

/// The only names that a Claude Code dispatch accepts. Claude Code maps each one to its current
/// model, and documents no way to list them.
const NAMES: [&str; 4] = ["haiku", "sonnet", "opus", "fable"];

pub fn catalog() -> Catalog {
    let harness = Harness::ClaudeCode;
    let models = NAMES
        .iter()
        .filter_map(|name| Name::parse(harness, name))
        .map(|name| Model {
            id: name.clone(),
            family: Some(name),
            levels: Effort::value_variants()
                .iter()
                .map(|effort| effort.name().to_owned())
                .collect(),
            status: None,
            released: 0.0,
        })
        .collect();
    Catalog { harness, models }
}
