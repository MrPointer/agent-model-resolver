//! Runs the built program, and checks its JSON and exit codes.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};
use tempfile::TempDir;

/// Uses every size, and leaves only `fable` unassigned.
const POLICY: &str = r#"
version = 1

[claude-code.sizes]
s = [{ family = "haiku" }]
m = [{ family = "sonnet" }, { family = "haiku" }]
l = [{ family = "opus" }, { family = "sonnet", effort = { high = "max" } }]
xl = [{ family = "opus" }]
"#;

/// A home folder and a separate folder to run in.
struct Setup {
    folder: TempDir,
    run_in: PathBuf,
    env: Vec<(&'static str, String)>,
}

impl Setup {
    fn empty() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let run_in = folder.path().join("work");
        fs::create_dir_all(&run_in).unwrap();
        Self {
            folder,
            run_in,
            env: vec![("CLAUDECODE", "1".to_owned())],
        }
    }

    fn with_policy(policy: &str) -> Self {
        let setup = Self::empty();
        setup.write("home/.config/agent-model-resolver/policy.toml", policy);
        setup
    }

    /// A policy whose size `l` has these entries.
    fn with_large(entries: &str) -> Self {
        Self::with_policy(&format!(
            "version = 1\n[claude-code.sizes]\nl = [{entries}]\n"
        ))
    }

    fn path(&self, path: &str) -> PathBuf {
        self.folder.path().join(path)
    }

    fn write(&self, path: &str, content: &str) -> PathBuf {
        let path = self.path(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    fn output(&self, args: &[&str]) -> (i32, String) {
        let output = Command::new(env!("CARGO_BIN_EXE_agent-model-resolver"))
            .args(args)
            .current_dir(&self.run_in)
            .env_remove("CLAUDECODE")
            .env_remove("OPENCODE")
            .env_remove("XDG_CONFIG_HOME")
            .env("HOME", self.path("home"))
            .envs(self.env.iter().map(|(name, value)| (name, value)))
            .output()
            .unwrap();
        let stdout = String::from_utf8(output.stdout).unwrap();
        (output.status.code().unwrap(), stdout)
    }

    fn run(&self, args: &[&str]) -> (i32, Value) {
        let (code, stdout) = self.output(args);
        let json = serde_json::from_str(&stdout)
            .unwrap_or_else(|error| panic!("stdout is not JSON ({error}): {stdout}"));
        (code, json)
    }

    /// Resolves size `l` at effort `high`, with more arguments.
    fn resolve_large(&self, args: &[&str]) -> (i32, Value) {
        let mut all = vec!["resolve", "--size", "l", "--effort", "high"];
        all.extend(args);
        self.run(&all)
    }

    fn assert_error(&self, args: &[&str], code: &str, parts: &[&str]) {
        let (exit, json) = self.run(args);
        assert_eq!(exit, 2, "{json}");
        assert_eq!(json["error"]["code"], code, "{json}");
        let message = json["error"]["message"].as_str().unwrap();
        for part in parts {
            assert!(message.contains(part), "`{part}` is not in: {message}");
        }
    }
}

fn dispatches(json: &Value) -> Vec<&str> {
    let options = json["options"].as_array().expect("options");
    options
        .iter()
        .map(|option| option["dispatch"].as_str().unwrap())
        .collect()
}

fn warning_codes(json: &Value) -> Vec<&str> {
    let warnings = json["warnings"].as_array().expect("warnings");
    warnings
        .iter()
        .map(|warning| warning["code"].as_str().unwrap())
        .collect()
}

fn same_file(left: &str, right: &Path) -> bool {
    fs::canonicalize(left).unwrap() == fs::canonicalize(right).unwrap()
}

#[test]
fn resolve_prints_the_ranked_options() {
    let setup = Setup::with_policy(POLICY);
    let (code, json) = setup.resolve_large(&[]);
    let policy = setup.path("home/.config/agent-model-resolver/policy.toml");
    assert_eq!(code, 0);
    assert_eq!(
        json,
        json!({
            "harness": "claude-code",
            "policy": policy,
            "exclusions": { "providers": [], "models": [] },
            "size": "l",
            "effort": "high",
            "options": [
                {
                    "dispatch": "opus",
                    "provider": "anthropic",
                    "requested_effort": "high",
                    "effort": "high",
                    "status": null,
                },
                {
                    "dispatch": "sonnet",
                    "provider": "anthropic",
                    "requested_effort": "high",
                    "effort": "max",
                    "status": null,
                },
            ],
            "warnings": [],
        })
    );
}

#[test]
fn list_prints_every_size_and_effort() {
    let (code, json) = Setup::with_policy(POLICY).run(&["list"]);
    assert_eq!(code, 0, "{json}");
    let sizes = json["sizes"].as_object().expect("sizes");
    assert_eq!(sizes.len(), 4);
    for (size, first) in [
        ("s", "haiku"),
        ("m", "sonnet"),
        ("l", "opus"),
        ("xl", "opus"),
    ] {
        for effort in ["low", "medium", "high", "xhigh", "max"] {
            let option = &sizes[size][effort][0];
            assert_eq!(option["dispatch"], first);
            assert_eq!(option["requested_effort"], effort);
        }
    }
    assert_eq!(
        json["unassigned_families"],
        json!([{
            "name": "fable",
            "message": "`fable` is not in your policy. Add it to a size or to the ignore list.",
        }])
    );
}

/// Starts a fake `opencode` program that prints the saved model list.
#[test]
fn list_uses_the_models_that_opencode_reports() {
    let policy = r#"
version = 1

[opencode.sizes]
s = [{ family = "openai/gpt-luna" }]
m = [{ family = "openai/gpt-terra" }]
l = [{ family = "openai/gpt-sol" }]
xl = [{ model = "openai/gpt-6.3-astra" }]

[opencode.ignore]
providers = ["opencode"]
"#;
    let mut setup = Setup::with_policy(policy);
    let fake = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/bin");
    let path = std::env::var("PATH").unwrap();
    setup.env = vec![
        ("OPENCODE", "1".to_owned()),
        ("PATH", format!("{fake}:{path}")),
    ];

    let (code, json) = setup.run(&["list"]);
    assert_eq!(code, 0, "{json}");
    assert_eq!(json["harness"], "opencode");
    for (size, dispatch) in [
        ("s", "openai/gpt-6-luna#high"),
        ("m", "openai/gpt-6.1-terra#high"),
        ("l", "openai/gpt-6.2-sol#high"),
        ("xl", "openai/gpt-6.3-astra#high"),
    ] {
        assert_eq!(json["sizes"][size]["high"][0]["dispatch"], dispatch);
    }
    assert_eq!(json["unassigned_families"], json!([]));
    assert_eq!(json["warnings"], json!([]));
}

#[test]
fn list_fails_but_prints_everything_if_a_size_has_no_option() {
    let (code, json) = Setup::with_large(r#"{ family = "opus" }"#).run(&["list"]);
    assert_eq!(code, 1);
    assert_eq!(json["sizes"]["l"]["low"][0]["dispatch"], "opus");
    assert_eq!(json["sizes"]["s"]["low"], json!([]));
}

#[test]
fn list_gives_each_warning_once() {
    let (_, json) = Setup::with_large(r#"{ family = "opsu" }"#).run(&["list"]);
    assert_eq!(warning_codes(&json), ["unusable_entry"]);
}

#[test]
fn the_ignore_list_hides_a_family_but_does_not_block_it() {
    let policy = format!("{POLICY}\n[claude-code.ignore]\nfamilies = [\"fable\", \"opus\"]\n");
    let setup = Setup::with_policy(&policy);
    let (_, json) = setup.run(&["list"]);
    assert_eq!(json["unassigned_families"], json!([]));
    let (_, json) = setup.resolve_large(&[]);
    assert_eq!(dispatches(&json), ["opus", "sonnet"]);
}

#[test]
fn resolve_fails_if_the_size_has_no_option() {
    let setup = Setup::with_large("");
    for size in ["l", "s"] {
        let (code, json) = setup.run(&["resolve", "--size", size, "--effort", "low"]);
        assert_eq!(code, 1);
        assert_eq!(json["options"], json!([]));
    }
}

#[test]
fn wrong_flags_are_json_errors() {
    let setup = Setup::with_policy(POLICY);
    setup.assert_error(&["resolve", "--effort", "high"], "usage", &["--size"]);
    setup.assert_error(&["resolve", "--size", "l"], "usage", &["--effort"]);
    setup.assert_error(
        &["resolve", "--size", "xs", "--effort", "low"],
        "usage",
        &["xs"],
    );
    setup.assert_error(&["list", "--exclude", "opus"], "usage", &["--exclude"]);
    setup.assert_error(&[], "usage", &["subcommand"]);
}

#[test]
fn help_and_version_are_plain_text() {
    let setup = Setup::empty();
    let (code, version) = setup.output(&["--version"]);
    assert_eq!(code, 0);
    assert_eq!(
        version.trim(),
        concat!("agent-model-resolver ", env!("CARGO_PKG_VERSION"))
    );
    let (code, help) = setup.output(&["--help"]);
    assert_eq!(code, 0);
    assert!(help.contains("Usage:"), "{help}");
}

#[test]
fn the_harness_comes_from_the_flag_or_the_only_marker() {
    let mut setup = Setup::with_policy(POLICY);
    let (_, json) = setup.run(&["list"]);
    assert_eq!(json["harness"], "claude-code");

    setup.env = vec![];
    setup.assert_error(&["list"], "harness_not_detected", &["--harness"]);
    let (code, json) = setup.run(&["list", "--harness", "claude-code"]);
    assert_eq!((code, &json["harness"]), (0, &json!("claude-code")));

    setup.env = vec![("CLAUDECODE", "1".to_owned()), ("OPENCODE", "1".to_owned())];
    setup.assert_error(&["list"], "harness_ambiguous", &["--harness"]);
    let (code, json) = setup.run(&["list", "--harness", "claude-code"]);
    assert_eq!((code, &json["harness"]), (0, &json!("claude-code")));
}

#[test]
fn a_missing_policy_is_an_error_that_names_the_expected_file() {
    Setup::empty().assert_error(
        &["list"],
        "policy_not_found",
        &["home/.config/agent-model-resolver/policy.toml"],
    );
}

#[test]
fn two_policy_files_in_one_place_are_an_error_that_names_both() {
    let setup = Setup::with_policy(POLICY);
    setup.write("home/.config/agent-model-resolver/policy.json", "{}");
    setup.assert_error(
        &["list"],
        "policy_conflict",
        &["policy.toml", "policy.json"],
    );

    let setup = Setup::with_policy(POLICY);
    fs::create_dir(setup.path("work/.git")).unwrap();
    setup.write("work/.agent-model-resolver.yaml", "");
    setup.write("work/.agent-model-resolver.yml", "");
    setup.assert_error(
        &["list"],
        "policy_conflict",
        &[".agent-model-resolver.yaml", ".agent-model-resolver.yml"],
    );
}

#[test]
#[cfg(unix)]
fn a_policy_folder_that_cannot_be_read_is_not_reported_as_missing() {
    use std::os::unix::fs::PermissionsExt;

    let setup = Setup::with_policy(POLICY);
    let folder = setup.path("home/.config/agent-model-resolver");
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o000)).unwrap();
    setup.assert_error(&["list"], "policy_unreadable", &["policy.toml"]);
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn an_unsupported_version_is_reported_before_other_problems() {
    let setup = Setup::with_policy("version = 2\nnew_key = true\n");
    setup.assert_error(
        &["list"],
        "policy_version_unsupported",
        &["policy.toml", "2"],
    );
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
        Setup::with_policy(policy).assert_error(&["list"], "policy_invalid", &[part]);
    }
}

#[test]
fn a_policy_without_the_running_harness_is_an_error() {
    Setup::with_policy("version = 1\n[opencode.sizes]\n").assert_error(
        &["list"],
        "policy_harness_missing",
        &["claude-code"],
    );
}

#[test]
fn every_format_gives_the_same_result() {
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
    let (_, expected) = Setup::with_policy(POLICY).resolve_large(&[]);
    assert_eq!(dispatches(&expected), ["opus", "sonnet"]);
    for (extension, policy) in [("yaml", yaml), ("yml", yaml), ("json", json)] {
        let setup = Setup::empty();
        let file = format!("home/.config/agent-model-resolver/policy.{extension}");
        setup.write(&file, policy);
        let (code, json) = setup.resolve_large(&[]);
        assert_eq!(code, 0, "{json}");
        assert_eq!(json["options"], expected["options"], "{extension}");
    }
}

#[test]
fn the_user_policy_follows_xdg_config_home() {
    let mut setup = Setup::with_policy("not valid");
    let policy = setup.write("xdg/agent-model-resolver/policy.toml", POLICY);
    let folder = setup.path("xdg").display().to_string();
    setup.env.push(("XDG_CONFIG_HOME", folder));
    let (code, json) = setup.run(&["list"]);
    assert_eq!(code, 0, "{json}");
    assert_eq!(json["policy"], json!(policy));
}

#[test]
fn a_project_policy_replaces_the_user_policy() {
    let project = "version = 1\n[claude-code.sizes]\nl = [{ family = \"fable\" }]\n";
    for worktree in [false, true] {
        let mut setup = Setup::with_policy(POLICY);
        let policy = setup.write("work/.agent-model-resolver.toml", project);
        if worktree {
            setup.write("work/.git", "gitdir: elsewhere\n");
        } else {
            fs::create_dir(setup.path("work/.git")).unwrap();
        }
        setup.run_in = setup.path("work/some/folder");
        fs::create_dir_all(&setup.run_in).unwrap();

        let (code, json) = setup.resolve_large(&[]);
        assert_eq!(code, 0, "{json}");
        assert_eq!(dispatches(&json), ["fable"]);
        assert!(same_file(json["policy"].as_str().unwrap(), &policy));

        let (code, _) = setup.run(&["resolve", "--size", "s", "--effort", "low"]);
        assert_eq!(code, 1, "the user policy must not fill the gap");
    }
}

#[test]
fn a_project_policy_needs_a_repository() {
    let setup = Setup::with_policy(POLICY);
    setup.write("work/.agent-model-resolver.toml", "not valid");
    let (code, json) = setup.resolve_large(&[]);
    assert_eq!(code, 0, "{json}");
    assert_eq!(dispatches(&json), ["opus", "sonnet"]);
}

#[test]
fn an_excluded_model_is_removed_at_every_effort() {
    let setup = Setup::with_policy(POLICY);
    for value in ["opus", "opus#low"] {
        let (code, json) = setup.resolve_large(&["--exclude", value]);
        assert_eq!(code, 0);
        assert_eq!(dispatches(&json), ["sonnet"]);
        assert_eq!(json["exclusions"]["models"], json!([value]));
        assert_eq!(json["warnings"], json!([]));
    }
    let (code, json) = setup.resolve_large(&["--exclude", "opus", "--exclude", "sonnet"]);
    assert_eq!((code, dispatches(&json)), (1, vec![]));
}

#[test]
fn an_excluded_provider_removes_all_of_its_models() {
    let setup = Setup::with_policy(POLICY);
    let (code, json) = setup.resolve_large(&["--exclude-provider", "anthropic"]);
    assert_eq!((code, dispatches(&json)), (1, vec![]));
    assert_eq!(json["exclusions"]["providers"], json!(["anthropic"]));
    let (code, _) = setup.run(&["list", "--exclude-provider", "anthropic"]);
    assert_eq!(code, 1);
}

#[test]
fn an_exclusion_that_matches_nothing_in_the_policy_gives_a_warning() {
    let setup = Setup::with_policy(POLICY);
    let (code, json) = setup.resolve_large(&["--exclude", "opsu", "--exclude-provider", "openai"]);
    assert_eq!(code, 0);
    assert_eq!(dispatches(&json), ["opus", "sonnet"]);
    assert_eq!(
        warning_codes(&json),
        ["unmatched_exclusion", "unmatched_exclusion"]
    );
    let warnings = json["warnings"].to_string();
    assert!(warnings.contains("opsu") && warnings.contains("openai"));

    // `haiku` is not in size `l`, but it is in the policy.
    let (_, json) = setup.resolve_large(&["--exclude", "haiku"]);
    assert_eq!(json["warnings"], json!([]));
}

#[test]
fn an_unusable_entry_gives_a_warning_and_the_next_one_is_used() {
    let setup = Setup::with_large(
        r#"{ family = "opsu" }, { model = "claude-opus-5-6" }, { model = "opus" }, { family = "sonnet" }"#,
    );
    let (code, json) = setup.resolve_large(&[]);
    assert_eq!(code, 0);
    assert_eq!(dispatches(&json), ["sonnet"]);
    assert_eq!(warning_codes(&json), ["unusable_entry"; 3]);
    let first = json["warnings"][0]["message"].as_str().unwrap();
    assert!(first.contains("opsu") && first.contains("`l`"), "{first}");
}

#[test]
fn a_repeated_model_is_used_once_and_gives_a_warning() {
    let setup = Setup::with_large(
        r#"{ family = "opus" }, { family = "sonnet" }, { family = "opus", effort = { high = "low" } }"#,
    );
    let (_, json) = setup.resolve_large(&[]);
    assert_eq!(dispatches(&json), ["opus", "sonnet"]);
    assert_eq!(json["options"][0]["effort"], "high");
    assert_eq!(warning_codes(&json), ["repeated_model"]);
}

#[test]
fn an_effort_map_with_an_unknown_level_gives_a_warning() {
    let setup = Setup::with_large(r#"{ family = "opus", effort = { high = "ultra" } }"#);
    let (code, json) = setup.resolve_large(&[]);
    assert_eq!(code, 0);
    assert_eq!(json["options"][0]["effort"], "high");
    assert_eq!(warning_codes(&json), ["unknown_effort_level"]);
    assert!(json["warnings"].to_string().contains("ultra"));
}
