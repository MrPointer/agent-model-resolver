use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use clap::ValueEnum;
use config::{Config, ConfigError, File, FileFormat};
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};

use crate::catalog::Name;
use crate::effort::Effort;
use crate::error::Error;
use crate::harness::Harness;

/// The only format version that this program reads.
const VERSION: i64 = 1;

/// The file extensions of a policy, and the format that each one means.
const FORMATS: [(&str, FileFormat); 4] = [
    ("toml", FileFormat::Toml),
    ("yaml", FileFormat::Yaml),
    ("yml", FileFormat::Yaml),
    ("json", FileFormat::Json),
];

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
        let file = locate(folder, env)?;
        let sections = file.parse(&file.read()?)?;
        Self::select(harness, file.path, sections)
    }

    /// Keeps only the section of one harness.
    fn select(
        harness: Harness,
        path: PathBuf,
        sections: Vec<(Harness, Section)>,
    ) -> Result<Self, Error> {
        let section = sections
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

/// A policy file that was found, but not read yet.
#[derive(Debug)]
struct PolicyFile {
    path: PathBuf,
    format: FileFormat,
}

fn locate(folder: &Path, env: impl Fn(&str) -> Option<OsString>) -> Result<PolicyFile, Error> {
    if let Some(root) = repository_root(folder)
        && let Some(file) = find(root, ".agent-model-resolver")?
    {
        return Ok(file);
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
fn find(folder: &Path, stem: &str) -> Result<Option<PolicyFile>, Error> {
    let mut found = Vec::new();
    for (extension, format) in FORMATS {
        let path = folder.join(format!("{stem}.{extension}"));
        match fs::metadata(&path) {
            Ok(_) => found.push(PolicyFile { path, format }),
            Err(error)
                if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {}
            Err(source) => return Err(Error::PolicyUnreadable { path, source }),
        }
    }
    if found.len() > 1 {
        let paths = found.into_iter().map(|file| file.path);
        return Err(Error::PolicyConflict(paths.collect()));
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

impl PolicyFile {
    fn read(&self) -> Result<String, Error> {
        let bytes = fs::read(&self.path).map_err(|source| Error::PolicyUnreadable {
            path: self.path.clone(),
            source,
        })?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Checks the sections of every harness, so that a mistake shows up in each of them.
    /// Uses the path only for error messages.
    fn parse(&self, text: &str) -> Result<Vec<(Harness, Section)>, Error> {
        let invalid = |message: String| Error::PolicyInvalid {
            path: self.path.clone(),
            message,
        };
        let config_error = |error: ConfigError| invalid(error.to_string());

        // Some editors start a file with a byte order mark, which the JSON parser rejects.
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let config = Config::builder()
            .add_source(File::from_str(text, self.format))
            .build()
            .map_err(config_error)?;
        let version = config.get_int("version").map_err(config_error)?;
        if version != VERSION {
            return Err(Error::PolicyVersion {
                path: self.path.clone(),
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
    use tempfile::TempDir;

    use super::*;

    const README: &str = include_str!("../README.md");
    const POLICY_GUIDE: &str = include_str!("../docs/policy.md");

    /// Parses a policy as if it came from `policy.{extension}`.
    fn parse(extension: &str, text: &str) -> Result<Vec<(Harness, Section)>, Error> {
        let (_, format) = FORMATS
            .into_iter()
            .find(|(other, _)| *other == extension)
            .expect("a supported extension");
        let path = PathBuf::from(format!("policy.{extension}"));
        PolicyFile { path, format }.parse(text)
    }

    /// Parses the first TOML block of a document, which is its example policy.
    fn parse_example(document: &str) -> Vec<(Harness, Section)> {
        let (_, rest) = document
            .split_once("```toml\n")
            .expect("the document has a TOML block");
        let (policy, _) = rest.split_once("```").expect("the TOML block ends");
        parse("toml", policy).unwrap()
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
        let sections = parse_example(README);
        assert!(!sections.is_empty());
        assert_covers_every_size(&sections);
    }

    #[test]
    fn the_policy_guide_example_covers_every_size_of_every_harness() {
        let sections = parse_example(POLICY_GUIDE);
        assert_eq!(sections.len(), Harness::value_variants().len());
        assert_covers_every_size(&sections);
    }

    const USER_POLICY: &str = "home/.config/agent-model-resolver/policy.toml";

    /// A home folder, and a separate folder `work` to run in.
    struct Folders(TempDir);

    impl Folders {
        fn new() -> Self {
            let folders = Self(tempfile::tempdir().unwrap());
            fs::create_dir(folders.path("work")).unwrap();
            folders
        }

        fn path(&self, path: &str) -> PathBuf {
            self.0.path().join(path)
        }

        fn write(&self, path: &str, content: &str) -> PathBuf {
            let path = self.path(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, content).unwrap();
            path
        }

        fn env(&self, name: &str) -> Option<OsString> {
            (name == "HOME").then(|| self.path("home").into())
        }

        fn locate(&self) -> Result<PolicyFile, Error> {
            locate(&self.path("work"), |name| self.env(name))
        }

        fn load(&self, folder: &str) -> Result<Policy, Error> {
            Policy::load(Harness::ClaudeCode, &self.path(folder), |name| {
                self.env(name)
            })
        }
    }

    fn assert_error(error: &Error, code: &str, parts: &[&str]) {
        let message = error.to_string();
        assert_eq!(error.code(), code, "{message}");
        for part in parts {
            assert!(message.contains(part), "`{part}` is not in: {message}");
        }
    }

    #[test]
    fn a_missing_policy_is_an_error_that_names_the_expected_file() {
        let error = Folders::new().locate().unwrap_err();
        assert_error(&error, "policy_not_found", &[USER_POLICY]);
    }

    #[test]
    fn two_policy_files_in_one_place_are_an_error_that_names_both() {
        let folders = Folders::new();
        folders.write(USER_POLICY, "");
        folders.write("home/.config/agent-model-resolver/policy.json", "");
        let error = folders.locate().unwrap_err();
        assert_error(&error, "policy_conflict", &["policy.toml", "policy.json"]);

        let folders = Folders::new();
        folders.write(USER_POLICY, "");
        fs::create_dir(folders.path("work/.git")).unwrap();
        folders.write("work/.agent-model-resolver.yaml", "");
        folders.write("work/.agent-model-resolver.yml", "");
        let error = folders.locate().unwrap_err();
        assert_error(
            &error,
            "policy_conflict",
            &[".agent-model-resolver.yaml", ".agent-model-resolver.yml"],
        );
    }

    #[test]
    #[cfg(unix)]
    fn a_policy_folder_that_cannot_be_read_is_not_reported_as_missing() {
        use std::os::unix::fs::PermissionsExt;

        let folders = Folders::new();
        let policy = folders.write(USER_POLICY, "");
        let folder = policy.parent().unwrap();
        fs::set_permissions(folder, fs::Permissions::from_mode(0o000)).unwrap();
        let result = folders.locate();
        fs::set_permissions(folder, fs::Permissions::from_mode(0o700)).unwrap();
        assert_error(&result.unwrap_err(), "policy_unreadable", &["policy.toml"]);
    }

    #[test]
    fn the_user_policy_follows_xdg_config_home() {
        let folder = user_folder(|name| match name {
            "XDG_CONFIG_HOME" => Some("/xdg".into()),
            "HOME" => Some("/home".into()),
            _ => None,
        });
        assert_eq!(folder.unwrap(), Path::new("/xdg/agent-model-resolver"));
    }

    #[test]
    fn a_project_policy_replaces_the_user_policy() {
        for worktree in [false, true] {
            let folders = Folders::new();
            folders.write(USER_POLICY, "version = 1\n[claude-code.sizes]\ns = []\n");
            let policy = folders.write(
                "work/.agent-model-resolver.toml",
                "version = 1\n[claude-code.sizes]\nl = []\n",
            );
            if worktree {
                folders.write("work/.git", "gitdir: elsewhere\n");
            } else {
                fs::create_dir(folders.path("work/.git")).unwrap();
            }
            let loaded = folders.load("work/some/folder").unwrap();
            assert_eq!(loaded.path, policy);
            let sizes: Vec<_> = loaded.section.sizes.into_keys().collect();
            assert_eq!(sizes, [Size::L], "the user policy must not fill the gap");
        }
    }

    #[test]
    fn a_project_policy_needs_a_repository() {
        let folders = Folders::new();
        let policy = folders.write(USER_POLICY, "");
        folders.write("work/.agent-model-resolver.toml", "");
        assert_eq!(folders.locate().unwrap().path, policy);
    }

    #[test]
    fn a_policy_without_the_running_harness_is_an_error() {
        let sections = parse("toml", "version = 1\n[opencode.sizes]\n").unwrap();
        let path = PathBuf::from("policy.toml");
        let error = Policy::select(Harness::ClaudeCode, path, sections).unwrap_err();
        assert_error(&error, "policy_harness_missing", &["claude-code"]);
    }

    #[test]
    fn an_unsupported_version_is_reported_before_other_problems() {
        let error = parse("toml", "version = 2\nnew_key = true\n").unwrap_err();
        assert_error(&error, "policy_version_unsupported", &["policy.toml", "2"]);
    }

    #[test]
    fn an_invalid_policy_is_an_error() {
        for (policy, part) in [
            ("version = ", "policy.toml"),
            ("[claude-code.sizes]\n", "version"),
            ("version = 1\nclaude = 1\n", "claude"),
            ("version = 1\n[claude-code]\nsize = 1\n", "size"),
            ("version = 1\n[claude-code.sizes]\nxs = []\n", "xs"),
            ("version = 1\n[claude-code.ignore]\nfamily = []\n", "family"),
            (
                "version = 1\n[claude-code.sizes]\ns = [{ family = \"opus\", provider = \"a\" }]\n",
                "provider",
            ),
            (
                "version = 1\n[claude-code.sizes]\ns = [{ family = \"opus\", effort = { hi = \"max\" } }]\n",
                "hi",
            ),
            (
                "version = 1\n[claude-code.sizes]\ns = [{ family = \"opus\" }, { family = \"opus\", model = \"opus\" }]\n",
                "claude-code.sizes.s, entry 2",
            ),
            (
                "version = 1\n[claude-code.sizes]\ns = [{ effort = { low = \"max\" } }]\n",
                "claude-code.sizes.s, entry 1",
            ),
            (
                "version = 1\n[claude-code]\n[opencode.sizes]\nl = [{ family = \"gpt-sol\" }]\n",
                "gpt-sol",
            ),
            (
                "version = 1\n[claude-code]\n[opencode.ignore]\nmodels = [\"gpt-6\"]\n",
                "gpt-6",
            ),
        ] {
            let error = parse("toml", policy).unwrap_err();
            assert_error(&error, "policy_invalid", &[part]);
        }
    }

    #[test]
    fn every_format_gives_the_same_result() {
        let toml = r#"
version = 1
[claude-code.sizes]
l = [{ family = "opus" }, { family = "sonnet", effort = { high = "max" } }]
"#;
        let yaml = r"
version: 1
claude-code:
  sizes:
    l:
      - family: opus
      - family: sonnet
        effort: { high: max }
";
        let json = r#"{
            "version": 1,
            "claude-code": { "sizes": { "l": [
                { "family": "opus" },
                { "family": "sonnet", "effort": { "high": "max" } }
            ] } }
        }"#;
        for (extension, policy) in [
            ("toml", toml),
            ("yaml", yaml),
            ("yml", yaml),
            ("json", json),
        ] {
            let sections = parse(extension, policy).unwrap();
            let [(Harness::ClaudeCode, section)] = &sections[..] else {
                panic!("expected one section in {extension}: {sections:?}");
            };
            let [opus, sonnet] = &section.sizes[&Size::L][..] else {
                panic!("expected two entries in {extension}: {section:?}");
            };
            assert!(matches!(&opus.target, Target::Family(name) if name.name == "opus"));
            assert!(opus.effort.is_empty());
            assert!(matches!(&sonnet.target, Target::Family(name) if name.name == "sonnet"));
            let map = BTreeMap::from([(Effort::High, "max".to_owned())]);
            assert_eq!(sonnet.effort, map, "{extension}");
        }
    }

    #[test]
    fn a_byte_order_mark_is_ignored() {
        for (extension, policy) in [
            ("toml", "\u{feff}version = 1\n[claude-code.sizes]\n"),
            ("yaml", "\u{feff}version: 1\nclaude-code: {}\n"),
            ("json", "\u{feff}{ \"version\": 1, \"claude-code\": {} }"),
        ] {
            let sections = parse(extension, policy).unwrap();
            assert_eq!(sections.len(), 1, "{extension}");
        }
    }
}
