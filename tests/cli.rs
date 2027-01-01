//! Runs the built program, and checks its JSON and exit codes.

use std::fs;
use std::path::PathBuf;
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

    fn write(&self, path: &str, content: &str) {
        let path = self.path(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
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
fn the_harness_flag_works_without_a_marker() {
    let mut setup = Setup::with_policy(POLICY);
    setup.env = vec![];
    let (code, json) = setup.run(&["list", "--harness", "claude-code"]);
    assert_eq!((code, &json["harness"]), (0, &json!("claude-code")));
}

#[test]
fn the_project_policy_is_found_from_the_current_folder() {
    let mut setup = Setup::with_policy(POLICY);
    setup.write(
        "work/.agent-model-resolver.toml",
        "version = 1\n[claude-code.sizes]\nl = [{ family = \"fable\" }]\n",
    );
    fs::create_dir(setup.path("work/.git")).unwrap();
    setup.run_in = setup.path("work/some/folder");
    fs::create_dir_all(&setup.run_in).unwrap();
    let (code, json) = setup.resolve_large(&[]);
    assert_eq!((code, dispatches(&json)), (0, vec!["fable"]));
}

#[test]
fn the_exclusion_flags_are_applied_and_printed() {
    let setup = Setup::with_policy(POLICY);
    let (code, json) = setup.resolve_large(&["--exclude", "opus"]);
    assert_eq!((code, dispatches(&json)), (0, vec!["sonnet"]));
    assert_eq!(json["exclusions"]["models"], json!(["opus"]));

    let (code, json) = setup.resolve_large(&["--exclude", "opus", "--exclude", "sonnet"]);
    assert_eq!((code, dispatches(&json)), (1, vec![]));

    let (code, json) = setup.resolve_large(&["--exclude-provider", "anthropic"]);
    assert_eq!((code, dispatches(&json)), (1, vec![]));
    assert_eq!(json["exclusions"]["providers"], json!(["anthropic"]));
    let (code, _) = setup.run(&["list", "--exclude-provider", "anthropic"]);
    assert_eq!(code, 1);
}
