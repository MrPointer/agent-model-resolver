use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use clap::ValueEnum;
use config::{Config, ConfigError, File};
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};

use crate::catalog::Name;
use crate::effort::Effort;
use crate::error::Error;
use crate::harness::Harness;

/// The only format version that this program reads.
const VERSION: i64 = 1;

const EXTENSIONS: [&str; 4] = ["toml", "yaml", "yml", "json"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Size {
    S,
    M,
    L,
    Xl,
}

impl Size {
    pub fn name(self) -> &'static str {
        match self {
            Self::S => "s",
            Self::M => "m",
            Self::L => "l",
            Self::Xl => "xl",
        }
    }
}

/// The part of a policy that belongs to one harness.
#[derive(Debug, Default)]
pub struct Section {
    pub sizes: BTreeMap<Size, Vec<Entry>>,
    pub ignore: Ignore,
}

#[derive(Debug)]
pub struct Entry {
    pub target: Target,
    pub effort: BTreeMap<Effort, String>,
}

#[derive(Debug)]
pub enum Target {
    /// The newest member of a family.
    Family(Name),
    /// An exact model.
    Model(Name),
}

impl Target {
    pub fn name(&self) -> &Name {
        match self {
            Self::Family(name) | Self::Model(name) => name,
        }
    }
}

/// What the report of unassigned families leaves out.
#[derive(Debug, Default)]
pub struct Ignore {
    pub families: Vec<Name>,
    pub providers: Vec<String>,
    pub models: Vec<Name>,
}

/// The policy that applies to one harness.
#[derive(Debug)]
pub struct Policy {
    pub path: PathBuf,
    pub section: Section,
}

impl Policy {
    /// Loads the project's policy if there is one, and the user's policy otherwise.
    pub fn load(
        harness: Harness,
        folder: &Path,
        env: impl Fn(&str) -> Option<OsString>,
    ) -> Result<Self, Error> {
        let path = locate(folder, env)?;
        let section = read(&path)?
            .into_iter()
            .find_map(|(owner, section)| (owner == harness).then_some(section));
        match section {
            Some(section) => Ok(Self { path, section }),
            None => Err(Error::PolicyHarnessMissing {
                path,
                harness: harness.name(),
            }),
        }
    }
}

fn locate(folder: &Path, env: impl Fn(&str) -> Option<OsString>) -> Result<PathBuf, Error> {
    if let Some(root) = repository_root(folder)
        && let Some(path) = find(root, ".agent-model-resolver")?
    {
        return Ok(path);
    }
    let folder = user_folder(env)?;
    find(&folder, "policy")?.ok_or_else(|| Error::PolicyNotFound(folder.join("policy.toml")))
}

/// The nearest folder that contains `.git`, which is a file in a worktree.
pub fn repository_root(folder: &Path) -> Option<&Path> {
    folder
        .ancestors()
        .find(|folder| folder.join(".git").exists())
}

/// The same path on macOS and Linux.
fn user_folder(env: impl Fn(&str) -> Option<OsString>) -> Result<PathBuf, Error> {
    let folder = |name| {
        env(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    let config = match folder("XDG_CONFIG_HOME") {
        Some(config) => config,
        None => folder("HOME").ok_or(Error::HomeNotSet)?.join(".config"),
    };
    Ok(config.join("agent-model-resolver"))
}

/// The only policy file in a folder. The `config` crate would silently use the first of several.
fn find(folder: &Path, stem: &str) -> Result<Option<PathBuf>, Error> {
    let mut found = Vec::new();
    for extension in EXTENSIONS {
        let path = folder.join(format!("{stem}.{extension}"));
        match fs::metadata(&path) {
            Ok(_) => found.push(path),
            Err(error)
                if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {}
            Err(source) => return Err(Error::PolicyUnreadable { path, source }),
        }
    }
    if found.len() > 1 {
        return Err(Error::PolicyConflict(found));
    }
    Ok(found.pop())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPolicy {
    /// Checked before the rest of the file.
    #[serde(rename = "version")]
    _version: IgnoredAny,
    #[serde(rename = "claude-code")]
    claude_code: Option<RawSection>,
    opencode: Option<RawSection>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSection {
    #[serde(default)]
    sizes: BTreeMap<Size, Vec<RawEntry>>,
    #[serde(default)]
    ignore: RawIgnore,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawEntry {
    family: Option<String>,
    model: Option<String>,
    #[serde(default)]
    effort: BTreeMap<Effort, String>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RawIgnore {
    families: Vec<String>,
    providers: Vec<String>,
    models: Vec<String>,
}

/// Reads and checks the sections of every harness, so that a mistake shows up in each of them.
fn read(path: &Path) -> Result<Vec<(Harness, Section)>, Error> {
    let invalid = |message: String| Error::PolicyInvalid {
        path: path.to_owned(),
        message,
    };
    let config_error = |error: ConfigError| invalid(error.to_string());

    // The `config` crate reports an unreadable file as invalid, so check that first.
    fs::File::open(path).map_err(|source| Error::PolicyUnreadable {
        path: path.to_owned(),
        source,
    })?;
    let config = Config::builder()
        .add_source(File::from(path))
        .build()
        .map_err(config_error)?;
    let version = config.get_int("version").map_err(config_error)?;
    if version != VERSION {
        return Err(Error::PolicyVersion {
            path: path.to_owned(),
            version,
            supported: VERSION,
        });
    }

    let raw: RawPolicy = config.try_deserialize().map_err(config_error)?;
    [
        (Harness::ClaudeCode, raw.claude_code),
        (Harness::OpenCode, raw.opencode),
    ]
    .into_iter()
    .filter_map(|(harness, section)| Some((harness, section?)))
    .map(|(harness, section)| Ok((harness, section.check(harness).map_err(invalid)?)))
    .collect()
}

impl RawSection {
    fn check(self, harness: Harness) -> Result<Section, String> {
        let mut sizes = BTreeMap::new();
        for (size, entries) in self.sizes {
            let entries: Result<Vec<_>, _> = entries
                .into_iter()
                .enumerate()
                .map(|(index, entry)| {
                    entry.check(harness).map_err(|message| {
                        let (harness, size) = (harness.name(), size.name());
                        format!("{harness}.sizes.{size}, entry {}: {message}", index + 1)
                    })
                })
                .collect();
            sizes.insert(size, entries?);
        }
        let names = |list: &str, values: Vec<String>| -> Result<Vec<Name>, String> {
            let names = values.iter().map(|value| parse_name(harness, value));
            names
                .collect::<Result<_, _>>()
                .map_err(|message| format!("{}.ignore.{list}: {message}", harness.name()))
        };
        Ok(Section {
            sizes,
            ignore: Ignore {
                families: names("families", self.ignore.families)?,
                providers: self.ignore.providers,
                models: names("models", self.ignore.models)?,
            },
        })
    }
}

impl RawEntry {
    fn check(self, harness: Harness) -> Result<Entry, String> {
        let target = match (self.family, self.model) {
            (Some(family), None) => Target::Family(parse_name(harness, &family)?),
            (None, Some(model)) => Target::Model(parse_name(harness, &model)?),
            _ => return Err("use exactly one of `family` and `model`".to_owned()),
        };
        Ok(Entry {
            target,
            effort: self.effort,
        })
    }
}

fn parse_name(harness: Harness, value: &str) -> Result<Name, String> {
    Name::parse(harness, value).ok_or_else(|| match harness.only_provider() {
        Some(_) => "a name is empty".to_owned(),
        None => format!("`{value}` must include its provider, as in `provider/name`"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const README: &str = include_str!("../README.md");
    const POLICY_GUIDE: &str = include_str!("../docs/policy.md");

    /// Reads the first TOML block of a document, which is its example policy.
    fn read_example(document: &str) -> Vec<(Harness, Section)> {
        let (_, rest) = document
            .split_once("```toml\n")
            .expect("the document has a TOML block");
        let (policy, _) = rest.split_once("```").expect("the TOML block ends");
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("policy.toml");
        fs::write(&path, policy).unwrap();
        read(&path).unwrap()
    }

    fn assert_covers_every_size(sections: &[(Harness, Section)]) {
        for (harness, section) in sections {
            for size in Size::value_variants() {
                let entries = section.sizes.get(size).map_or(0, Vec::len);
                assert!(entries > 0, "{harness:?} has no entry for {size:?}");
            }
        }
    }

    #[test]
    fn the_readme_example_covers_every_size() {
        let sections = read_example(README);
        assert!(!sections.is_empty());
        assert_covers_every_size(&sections);
    }

    #[test]
    fn the_policy_guide_example_covers_every_size_of_every_harness() {
        let sections = read_example(POLICY_GUIDE);
        assert_eq!(sections.len(), Harness::value_variants().len());
        assert_covers_every_size(&sections);
    }
}
