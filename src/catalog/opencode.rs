use std::ffi::OsString;
use std::io::{ErrorKind, Read};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use serde::Deserialize;

use super::{Catalog, Model, Name};
use crate::clock::{Instant, sleep};
use crate::error::Error;
use crate::harness::Harness;

const PROGRAM: &str = "opencode";

/// How long to keep asking for a list that is not empty.
const LIMIT: Duration = Duration::from_secs(10);
/// The pause before asking again after a failure or an empty list.
const RETRY_PAUSE: Duration = Duration::from_millis(250);
/// The pause before asking again for models that are missing from the list.
const MISSING_MODEL_PAUSE: Duration = Duration::from_secs(1);
/// How often to check whether a call has ended.
const POLL_INTERVAL: Duration = Duration::from_millis(10);
/// How long to wait for more output after a call has ended.
const OUTPUT_PAUSE: Duration = Duration::from_millis(100);

/// Asks OpenCode for the models it offers in a folder. OpenCode can answer before it has loaded
/// all of them, so this asks once more if the list `is_complete` returns false.
pub fn catalog(folder: &Path, is_complete: impl Fn(&Catalog) -> bool) -> Result<Catalog, Error> {
    let ask = |deadline| answer(run(request(folder), deadline)?);
    load(ask, is_complete)
}

/// Decides when to `ask`, which makes one call and stops it at the deadline.
fn load(
    mut ask: impl FnMut(Instant) -> Result<Answer, Error>,
    is_complete: impl Fn(&Catalog) -> bool,
) -> Result<Catalog, Error> {
    let catalog = |models| Catalog {
        harness: Harness::OpenCode,
        models,
    };
    let first = catalog(wait_for_models(&mut ask)?);
    if is_complete(&first) {
        return Ok(first);
    }
    sleep(MISSING_MODEL_PAUSE);
    // The first list is usable, so no problem with the second call is an error.
    match ask(Instant::now() + LIMIT) {
        Ok(Answer::Models(models)) => Ok(catalog(models)),
        Ok(Answer::Nothing(_)) | Err(_) => Ok(first),
    }
}

fn wait_for_models(
    ask: &mut impl FnMut(Instant) -> Result<Answer, Error>,
) -> Result<Vec<Model>, Error> {
    let deadline = Instant::now() + LIMIT;
    let mut last_message = None;
    loop {
        match ask(deadline)? {
            Answer::Models(models) => return Ok(models),
            Answer::Nothing(message) => last_message = message.or(last_message),
        }
        if Instant::now() + RETRY_PAUSE >= deadline {
            return Err(Error::OpenCodeFailed {
                seconds: LIMIT.as_secs(),
                message: last_message.unwrap_or_else(|| "It gave no message.".to_owned()),
            });
        }
        sleep(RETRY_PAUSE);
    }
}

enum Answer {
    /// At least one model.
    Models(Vec<Model>),
    /// A failed or stopped call, or an empty list, with the reason if there is one.
    Nothing(Option<String>),
}

/// Reads the answer from the output of a call.
fn answer(output: Output) -> Result<Answer, Error> {
    let Output {
        status,
        stdout,
        stderr,
    } = output;
    let message = [&stderr, &stdout]
        .map(|output| String::from_utf8_lossy(output).trim().to_owned())
        .into_iter()
        .find(|message| !message.is_empty());
    match status {
        None => return Ok(Answer::Nothing(message)),
        Some(status) if !status.success() => {
            let message = message.unwrap_or_else(|| format!("It ended with {status}."));
            return Ok(Answer::Nothing(Some(message)));
        }
        Some(_) => {}
    }

    let response: Response = serde_json::from_slice(&stdout).map_err(Error::OpenCodeAnswer)?;
    if response.data.is_empty() {
        let message = "The model list is empty.".to_owned();
        return Ok(Answer::Nothing(Some(message)));
    }
    let models = response.data.into_iter().map(Model::from).collect();
    Ok(Answer::Models(models))
}

struct Output {
    /// `None` if the call was stopped at the deadline.
    status: Option<ExitStatus>,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

fn request(folder: &Path) -> Command {
    let mut location = OsString::from("location[directory]=");
    location.push(folder);
    let mut command = Command::new(PROGRAM);
    // `opencode api GET /api/model` would ignore the folder without an error.
    command.args(["api", "model.list", "--param"]).arg(location);
    command
}

/// Runs a command, and stops it at the deadline.
fn run(mut command: Command, deadline: Instant) -> Result<Output, Error> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(Error::OpenCodeNotRun)?;
    let stdout = child.stdout.take().map(read);
    let stderr = child.stderr.take().map(read);

    let status = loop {
        if let Some(status) = child.try_wait().map_err(Error::OpenCodeNotRun)? {
            break Some(status);
        }
        if Instant::now() >= deadline {
            child.kill().map_err(Error::OpenCodeNotRun)?;
            child.wait().map_err(Error::OpenCodeNotRun)?;
            break None;
        }
        sleep(POLL_INTERVAL);
    };
    Ok(Output {
        status,
        stdout: stdout.map(collect).unwrap_or_default(),
        stderr: stderr.map(collect).unwrap_or_default(),
    })
}

/// Reads the output on its own thread, so that a full pipe never blocks the call.
fn read(mut pipe: impl Read + Send + 'static) -> Receiver<Vec<u8>> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut buffer = [0; 8192];
        loop {
            match pipe.read(&mut buffer) {
                Ok(0) => break,
                Ok(length) if sender.send(buffer[..length].to_vec()).is_ok() => {}
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Ok(_) | Err(_) => break,
            }
        }
    });
    receiver
}

/// Collects the output of a call that has ended. A background service that the call started can
/// keep the pipe open, so this does not wait for the pipe to close.
fn collect(chunks: Receiver<Vec<u8>>) -> Vec<u8> {
    let mut output = Vec::new();
    while let Ok(chunk) = chunks.recv_timeout(OUTPUT_PAUSE) {
        output.extend(chunk);
    }
    output
}

#[derive(Deserialize)]
struct Response {
    data: Vec<RawModel>,
}

#[derive(Deserialize)]
struct RawModel {
    #[serde(rename = "providerID")]
    provider: String,
    id: String,
    family: Option<String>,
    status: String,
    time: Time,
    variants: Vec<Variant>,
}

#[derive(Deserialize)]
struct Time {
    released: f64,
}

#[derive(Deserialize)]
struct Variant {
    id: String,
}

impl From<RawModel> for Model {
    fn from(raw: RawModel) -> Self {
        let name = |name| Name {
            provider: raw.provider.clone(),
            name,
        };
        Self {
            id: name(raw.id),
            family: raw.family.map(name),
            levels: raw.variants.into_iter().map(|variant| variant.id).collect(),
            status: Some(raw.status),
            released: raw.time.released,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::ExitStatusExt;

    use super::*;

    fn models(name: &str) -> Answer {
        let id = Name {
            provider: "openai".to_owned(),
            name: name.to_owned(),
        };
        Answer::Models(vec![Model {
            id,
            family: None,
            levels: Vec::new(),
            status: Some("active".to_owned()),
            released: 0.0,
        }])
    }

    fn nothing(message: &str) -> Answer {
        Answer::Nothing(Some(message.to_owned()))
    }

    /// Loads with one answer for each call. Returns the names in the list, and the number of calls.
    /// The list is complete if it has the model `needed`.
    fn load_from(answers: Vec<Answer>) -> (Vec<String>, usize) {
        let mut calls = 0;
        let mut answers = answers.into_iter();
        let ask = |_| {
            calls += 1;
            Ok(answers.next().expect("no more calls"))
        };
        let is_complete =
            |catalog: &Catalog| catalog.models.iter().any(|model| model.id.name == "needed");
        let catalog = load(ask, is_complete).expect("a list");
        let names = catalog.models.into_iter().map(|model| model.id.name);
        (names.collect(), calls)
    }

    #[test]
    fn a_complete_list_is_used_at_once() {
        let start = Instant::now();
        let result = load_from(vec![models("needed")]);
        assert_eq!(result, (vec!["needed".to_owned()], 1));
        assert_eq!(start.elapsed(), Duration::ZERO);
    }

    #[test]
    fn asks_again_after_a_failure_or_an_empty_list() {
        let start = Instant::now();
        let result = load_from(vec![nothing("empty"), nothing("failed"), models("needed")]);
        assert_eq!(result, (vec!["needed".to_owned()], 3));
        assert_eq!(start.elapsed(), RETRY_PAUSE * 2);
    }

    #[test]
    fn asks_once_more_after_a_second_if_a_model_is_missing() {
        for (second, expected) in [
            (models("needed"), "needed"),
            (models("late"), "late"),
            (nothing("failed"), "early"),
        ] {
            let start = Instant::now();
            let result = load_from(vec![models("early"), second]);
            assert_eq!(result, (vec![expected.to_owned()], 2));
            assert_eq!(start.elapsed(), Duration::from_secs(1));
        }
    }

    #[test]
    fn an_error_in_the_second_call_keeps_the_first_list() {
        let unreadable = || answer_from(Some(0), "not JSON", "");
        let not_run = || Err(Error::OpenCodeNotRun(ErrorKind::NotFound.into()));
        for second in [unreadable(), not_run()] {
            assert!(second.is_err());
            let mut answers = [Ok(models("early")), second].into_iter();
            let ask = |_| answers.next().expect("no more calls");
            let catalog = load(ask, |_| false).expect("the first list");
            assert_eq!(catalog.models[0].id.name, "early");
        }
    }

    #[test]
    fn the_second_call_for_a_missing_model_has_its_own_limit() {
        let start = Instant::now();
        let mut calls = 0;
        let ask = |deadline: Instant| {
            calls += 1;
            assert_eq!(deadline - Instant::now(), LIMIT);
            sleep(Duration::from_secs(9));
            Ok(models("early"))
        };
        load(ask, |_| false).expect("a list");
        assert_eq!(calls, 2);
        assert_eq!(start.elapsed(), Duration::from_secs(19));
    }

    #[test]
    fn a_lasting_failure_stops_after_ten_seconds_with_the_last_message() {
        let start = Instant::now();
        let mut calls = 0;
        let ask = |_| {
            calls += 1;
            Ok(match calls {
                1 => nothing("starting"),
                2 => nothing("the service is broken"),
                _ => Answer::Nothing(None),
            })
        };
        let error = load(ask, |_| true).expect_err("no list");
        assert_eq!(error.code(), "opencode_failed");
        let message = error.to_string();
        assert!(message.contains("the service is broken"), "{message}");
        assert!(message.contains("10 seconds"), "{message}");
        assert!(calls > 2);
        let elapsed = start.elapsed();
        let limit = Duration::from_secs(10);
        assert!(
            elapsed <= limit && elapsed >= limit - RETRY_PAUSE,
            "{elapsed:?}"
        );
    }

    #[test]
    fn a_call_that_never_ends_uses_up_the_limit() {
        let start = Instant::now();
        let mut calls = 0;
        let ask = |deadline: Instant| {
            calls += 1;
            sleep(deadline - Instant::now());
            Ok(nothing("waiting for the service"))
        };
        let error = load(ask, |_| true).expect_err("no list");
        assert!(error.to_string().contains("waiting for the service"));
        assert_eq!((calls, start.elapsed()), (1, Duration::from_secs(10)));
    }

    #[test]
    fn a_call_is_stopped_at_the_deadline() {
        let mut command = Command::new("sleep");
        command.arg("60");
        let start = std::time::Instant::now();
        let output = run(command, Instant::now()).expect("`sleep` starts");
        assert!(output.status.is_none());
        assert!(start.elapsed() < Duration::from_secs(30));
    }

    #[test]
    fn a_missing_program_is_an_error() {
        let command = Command::new("/no/such/folder/opencode");
        let Err(error) = run(command, Instant::now()) else {
            panic!("the program must not start");
        };
        assert_eq!(error.code(), "opencode_not_run");
    }

    #[test]
    fn output_that_stays_open_does_not_block() {
        let (sender, receiver) = mpsc::channel();
        sender.send(b"a ".to_vec()).unwrap();
        sender.send(b"list".to_vec()).unwrap();
        assert_eq!(collect(receiver), b"a list");
        drop(sender);
    }

    #[test]
    fn the_request_names_the_folder() {
        let command = request(Path::new("/some/my project"));
        assert_eq!(command.get_program(), "opencode");
        let arguments: Vec<_> = command.get_args().collect();
        assert_eq!(
            arguments,
            [
                "api",
                "model.list",
                "--param",
                "location[directory]=/some/my project"
            ]
        );
    }

    /// The answer of a call that ended with this exit code, or was stopped if there is none.
    fn answer_from(code: Option<i32>, stdout: &str, stderr: &str) -> Result<Answer, Error> {
        answer(Output {
            // The exit code is in the second byte of the raw status.
            status: code.map(|code| ExitStatus::from_raw(code << 8)),
            stdout: stdout.as_bytes().to_vec(),
            stderr: stderr.as_bytes().to_vec(),
        })
    }

    fn models_in(stdout: &str) -> Vec<Model> {
        match answer_from(Some(0), stdout, "") {
            Ok(Answer::Models(models)) => models,
            Ok(Answer::Nothing(message)) => panic!("no models: {message:?}"),
            Err(error) => panic!("{error}"),
        }
    }

    #[test]
    fn reads_the_saved_model_list() {
        let models = models_in(include_str!("../../tests/fixtures/opencode-models.json"));
        assert_eq!(models.len(), 27);
        let find = |name: &str| {
            let model = models.iter().find(|model| model.id.name == name);
            model.expect("the model is in the list")
        };

        let astra = find("gpt-6.3-astra");
        let family = Name {
            provider: "openai".to_owned(),
            name: "gpt-astra".to_owned(),
        };
        assert_eq!(astra.id.provider, "openai");
        assert_eq!(astra.family, Some(family));
        assert_eq!(
            astra.levels,
            ["low", "medium", "high", "xhigh", "max", "persistent"]
        );
        assert_eq!(astra.status.as_deref(), Some("active"));
        assert!(astra.released > find("gpt-6.2-astra").released);

        let iceman = find("iceman-free");
        assert_eq!(iceman.family, None);
        assert_eq!(iceman.levels, [""; 0]);
    }

    #[test]
    fn accepts_unknown_fields() {
        let models = models_in(
            r#"{"new": 1, "data": [{"id": "sol", "providerID": "openai", "new": 1,
                "status": "beta", "time": {"released": 1.5, "new": 1},
                "variants": [{"id": "high", "new": 1}]}]}"#,
        );
        assert_eq!(models[0].id.name, "sol");
        assert_eq!(models[0].levels, ["high"]);
    }

    #[test]
    fn a_missing_required_field_is_an_error_that_names_it() {
        let model = serde_json::json!({
            "id": "sol",
            "providerID": "openai",
            "status": "active",
            "time": { "released": 1 },
            "variants": [],
        });
        for field in ["id", "providerID", "status", "time", "variants"] {
            let mut model = model.clone();
            model.as_object_mut().unwrap().remove(field);
            let list = serde_json::json!({ "data": [model] }).to_string();
            let Err(error) = answer_from(Some(0), &list, "") else {
                panic!("`{field}` is required");
            };
            assert_eq!(error.code(), "opencode_answer_invalid");
            assert!(error.to_string().contains(field), "{error}");
        }
    }

    #[test]
    fn a_call_without_models_gives_the_reason() {
        let list = r#"{"data": []}"#;
        for (code, stdout, stderr, expected) in [
            (
                None,
                "{",
                "waiting for the service\n",
                "waiting for the service",
            ),
            (
                Some(1),
                "",
                "the service is broken\n",
                "the service is broken",
            ),
            (Some(1), "only on stdout\n", "", "only on stdout"),
            (Some(3), "", "", "3"),
            (Some(0), list, "", "empty"),
        ] {
            let Ok(Answer::Nothing(Some(message))) = answer_from(code, stdout, stderr) else {
                panic!("expected a reason that contains `{expected}`");
            };
            assert!(message.contains(expected), "{message}");
        }
    }
}
