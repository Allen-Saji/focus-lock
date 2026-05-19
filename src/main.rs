mod brave;
mod cli;
mod enforcer;
mod overlay;
mod password;
mod paths;
mod picker;
mod setup;
mod state;

use anyhow::Result;
use clap::Parser;
use cli::{Cli, Command};

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Start { duration } => cli::cmd_start(duration),
        Command::Status => cli::cmd_status(),
        Command::Unlock => cli::cmd_unlock(),
        Command::Setup => cli::cmd_setup(),
        Command::Teardown => cli::cmd_teardown(),
        Command::Enforce => enforcer::run(),
        Command::Overlay => overlay::run(),
        Command::SetPassword => cli::cmd_set_password(),
    }
}
