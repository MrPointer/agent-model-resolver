use clap::error::ErrorKind;
use clap::{Parser, Subcommand};

use crate::effort::Effort;
use crate::error::Error;
use crate::harness::Harness;
use crate::policy::Size;

/// Turns a task's size and effort into a model for the AI coding harness that is running
#[derive(Debug, Parser)]
#[command(version, arg_required_else_help = false)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Show the ranked options for every size and effort
    List {
        #[command(flatten)]
        common: Common,
    },
    /// Show the ranked options for one size and effort
    Resolve {
        /// Size of the task
        #[arg(long)]
        size: Size,
        /// Effort the task needs
        #[arg(long)]
        effort: Effort,
        /// Model to leave out, as printed in `dispatch`. Can be repeated
        #[arg(long, value_name = "MODEL")]
        exclude: Vec<String>,
        #[command(flatten)]
        common: Common,
    },
}

#[derive(Debug, clap::Args)]
pub struct Common {
    /// Harness to resolve for. Needed only if it cannot be detected
    #[arg(long)]
    pub harness: Option<Harness>,
    /// Provider to leave out. Can be repeated
    #[arg(long, value_name = "PROVIDER")]
    pub exclude_provider: Vec<String>,
}

#[derive(Debug)]
pub enum Invocation {
    Run(Command),
    /// Plain text that the caller asked for, such as `--help`.
    Print(String),
}

/// Reads the program's arguments.
pub fn parse() -> Result<Invocation, Error> {
    match Cli::try_parse() {
        Ok(cli) => Ok(Invocation::Run(cli.command)),
        Err(error) => {
            let text = error.render().to_string();
            match error.kind() {
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => Ok(Invocation::Print(text)),
                _ => Err(Error::Usage(text.trim_end().to_owned())),
            }
        }
    }
}
