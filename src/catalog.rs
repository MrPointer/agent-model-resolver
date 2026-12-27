mod claude;
mod opencode;

use std::path::Path;

use crate::error::Error;
use crate::harness::Harness;

/// The name of a model or a family, together with its provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name {
    pub provider: String,
    pub name: String,
}

impl Name {
    /// Reads a name as the policy writes it: `provider/name` if the harness can use several
    /// providers, and only `name` otherwise.
    pub fn parse(harness: Harness, value: &str) -> Option<Self> {
        let (provider, name) = match harness.only_provider() {
            Some(provider) => (provider, value),
            None => value.split_once('/')?,
        };
        if provider.is_empty() || name.is_empty() {
            return None;
        }
        Some(Self {
            provider: provider.to_owned(),
            name: name.to_owned(),
        })
    }

    /// Writes the name as the policy does.
    pub fn value(&self, harness: Harness) -> String {
        match harness.only_provider() {
            Some(_) => self.name.clone(),
            None => format!("{}/{}", self.provider, self.name),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Model {
    pub id: Name,
    pub family: Option<Name>,
    /// The effort levels the model offers. Empty if its effort cannot be set.
    pub levels: Vec<String>,
    pub status: Option<String>,
    /// The release date as a number that grows with time. 0 if the harness reports none.
    pub released: f64,
}

/// The models that a harness offers.
#[derive(Debug)]
pub struct Catalog {
    pub harness: Harness,
    pub models: Vec<Model>,
}

impl Catalog {
    /// Loads the models that the harness offers in a folder. `is_complete` tells whether a list has
    /// every model that the caller needs, because a harness can still be loading some of them.
    pub fn load(
        harness: Harness,
        folder: &Path,
        is_complete: impl Fn(&Self) -> bool,
    ) -> Result<Self, Error> {
        match harness {
            Harness::ClaudeCode => Ok(claude::catalog()),
            Harness::OpenCode => opencode::catalog(folder, is_complete),
        }
    }

    /// The value that a caller passes to the harness to start the model.
    pub fn dispatch(&self, model: &Model, level: Option<&str>) -> String {
        let value = model.id.value(self.harness);
        match (self.harness, level) {
            (Harness::OpenCode, Some(level)) => format!("{value}#{level}"),
            _ => value,
        }
    }
}
