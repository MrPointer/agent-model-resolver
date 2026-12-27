mod catalog;
mod cli;
mod clock;
mod effort;
mod error;
mod harness;
mod output;
mod policy;
mod resolve;

use std::env;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;
use std::slice;

use clap::ValueEnum;
use serde::Serialize;

use catalog::Catalog;
use cli::{Command, Common, Invocation};
use error::Error;
use harness::Harness;
use output::{Context, Exclusions, Failed, Failure, Listed, Resolved};
use policy::{Policy, Size};
use resolve::Resolver;

const SUCCESS: u8 = 0;
const NO_USABLE_OPTION: u8 = 1;
const FAILURE: u8 = 2;

fn main() -> ExitCode {
    let result = match cli::parse() {
        Ok(Invocation::Run(command)) => run(command),
        Ok(Invocation::Print(text)) => Ok((text, SUCCESS)),
        Err(error) => Err(error),
    };
    let (text, code) = result.unwrap_or_else(|error| {
        let error = Failure {
            code: error.code(),
            message: error.to_string(),
        };
        (json(&Failed { error }), FAILURE)
    });
    match writeln!(io::stdout(), "{}", text.trim_end()) {
        Ok(()) => ExitCode::from(code),
        Err(_) => ExitCode::from(FAILURE),
    }
}

/// Runs a command, and returns its output and exit code.
fn run(command: Command) -> Result<(String, u8), Error> {
    let (common, models) = match &command {
        Command::List { common } => (common, Vec::new()),
        Command::Resolve {
            common, exclude, ..
        } => (common, exclude.clone()),
    };
    let Common {
        harness,
        exclude_provider,
    } = common;
    let exclusions = Exclusions {
        providers: exclude_provider.clone(),
        models,
    };
    let read_env = |name: &str| env::var_os(name);
    let harness = Harness::detect(*harness, read_env)?;
    let folder = env::current_dir().map_err(Error::CurrentFolder)?;
    let Policy { path, section } = Policy::load(harness, &folder, read_env)?;
    let sizes = match &command {
        Command::List { .. } => Size::value_variants(),
        Command::Resolve { size, .. } => slice::from_ref(size),
    };
    let folder = policy::repository_root(&folder).unwrap_or(&folder);
    let catalog = Catalog::load(harness, folder, |catalog| {
        let resolver = Resolver {
            section: &section,
            catalog,
            exclusions: &exclusions,
        };
        resolver.matches_every_entry(sizes)
    })?;

    let resolver = Resolver {
        section: &section,
        catalog: &catalog,
        exclusions: &exclusions,
    };
    match command {
        Command::List { .. } => {
            let (sizes, warnings) = resolver.list();
            let unassigned_families = resolver.unassigned_families();
            let complete = sizes
                .values()
                .all(|efforts| efforts.values().all(|options| !options.is_empty()));
            let output = Listed {
                context: context(harness, &path, exclusions),
                sizes,
                unassigned_families,
                warnings,
            };
            Ok((json(&output), exit_code(complete)))
        }
        Command::Resolve { size, effort, .. } => {
            let (options, warnings) = resolver.resolve(size, effort);
            let usable = !options.is_empty();
            let output = Resolved {
                context: context(harness, &path, exclusions),
                size,
                effort,
                options,
                warnings,
            };
            Ok((json(&output), exit_code(usable)))
        }
    }
}

fn context(harness: Harness, policy: &Path, exclusions: Exclusions) -> Context {
    Context {
        harness,
        policy: policy.display().to_string(),
        exclusions,
    }
}

fn exit_code(usable: bool) -> u8 {
    if usable { SUCCESS } else { NO_USABLE_OPTION }
}

fn json(value: &impl Serialize) -> String {
    serde_json::to_string(value).expect("output types have only string keys and plain values")
}
