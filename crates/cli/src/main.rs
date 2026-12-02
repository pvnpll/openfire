mod cli;
mod output;
mod runner;

use std::process::ExitCode;
use std::sync::Arc;

use clap::Parser;
use openfire_core::{EnvOptions, GitHubClient, ReqwestGitHubClient, resolve_github_token};

use crate::cli::Cli;
use crate::runner::execute_command;

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let env_opts = EnvOptions::from_process();

    let token = match resolve_github_token(&env_opts) {
        Ok(tok) => tok,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::from(1);
        }
    };

    let client: Arc<dyn GitHubClient> = match ReqwestGitHubClient::new(token) {
        Ok(c) => Arc::new(c),
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::from(1);
        }
    };

    match execute_command(cli.command, client, &env_opts).await {
        Ok(stdout) => {
            print!("{stdout}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::from(1)
        }
    }
}
