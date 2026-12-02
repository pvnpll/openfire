use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};
use openfire_core::StackKey;

/// OpenFire: high-signal OSS contribution radar, Rule-4 pre-checker, and PR watchtower.
#[derive(Debug, Parser)]
#[command(name = "openfire", version, about)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand, PartialEq, Eq)]
pub enum Command {
    /// Discover open unassigned issues and run Rule-4 pre-checks across stacks and watchlist.
    Scan(ScanArgs),
    /// Run a live Rule-4 pre-check against a single GitHub issue URL or `owner/repo#number`.
    Check(CheckArgs),
    /// Triage open pull requests for a contributor (`Needs Action` vs `Waiting`).
    Prs(PrsArgs),
    /// Export merged external pull requests in TypeScript or JSON portfolio format.
    ExportMerged(ExportMergedArgs),
    /// Build and write a complete `snapshot.json` file for the OpenFire web workbench.
    Snapshot(SnapshotArgs),
}

#[derive(Debug, Args, PartialEq, Eq)]
pub struct ScanArgs {
    /// Comma-separated stack keys (`java`, `typescript`, `python`, `watchlist`).
    #[arg(long, value_name = "STACKS")]
    pub stack: Option<String>,

    /// Scan only repositories in `OPENFIRE_WATCHLIST` (or built-in starter watchlist).
    #[arg(long)]
    pub watchlist_only: bool,

    /// Maximum issues fetched per stack or repository search.
    #[arg(long, default_value_t = 12)]
    pub limit: usize,

    /// Include filtered-out issues and rejection reasons in text output.
    #[arg(long)]
    pub show_filtered: bool,

    /// Output structured JSON instead of formatted terminal text.
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args, PartialEq, Eq)]
pub struct CheckArgs {
    /// GitHub issue URL (`https://github.com/owner/repo/issues/123`) or `owner/repo#123`.
    pub target: String,

    /// Output structured JSON instead of formatted terminal text.
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args, PartialEq, Eq)]
pub struct PrsArgs {
    /// Override `OPENFIRE_GITHUB_USER` handle for PR lookup.
    #[arg(long)]
    pub author: Option<String>,

    /// Show only `Needs Action` PRs requiring immediate author updates.
    #[arg(long)]
    pub actionable: bool,

    /// Maximum number of open PRs to inspect.
    #[arg(long, default_value_t = 25)]
    pub limit: u8,

    /// Output structured JSON instead of formatted terminal text.
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ExportFormat {
    Ts,
    Json,
}

#[derive(Debug, Args, PartialEq, Eq)]
pub struct ExportMergedArgs {
    /// Override `OPENFIRE_GITHUB_USER` handle for merged PR export.
    #[arg(long)]
    pub author: Option<String>,

    /// Output format (`ts` for TypeScript array or `json`).
    #[arg(long, value_enum, default_value_t = ExportFormat::Ts)]
    pub format: ExportFormat,

    /// Maximum number of merged PRs to query.
    #[arg(long, default_value_t = 20)]
    pub limit: u8,

    /// Optional output file path; prints to stdout when omitted.
    #[arg(long, value_name = "PATH")]
    pub out: Option<PathBuf>,
}

#[derive(Debug, Args, PartialEq, Eq)]
pub struct SnapshotArgs {
    /// Destination path for generated JSON snapshot.
    #[arg(
        long,
        value_name = "PATH",
        default_value = "apps/web/data/snapshot.json"
    )]
    pub out: PathBuf,

    /// Override `OPENFIRE_GITHUB_USER` handle for Watchtower + merged exports.
    #[arg(long)]
    pub author: Option<String>,

    /// Comma-separated stack keys (`java`, `typescript`, `python`, `watchlist`).
    #[arg(long, value_name = "STACKS")]
    pub stack: Option<String>,

    /// Scan only watchlist repositories.
    #[arg(long)]
    pub watchlist_only: bool,

    /// Maximum issues fetched per stack or watchlist repo.
    #[arg(long, default_value_t = 12)]
    pub limit: usize,

    /// Maximum open/merged PRs fetched for Watchtower and Exports.
    #[arg(long, default_value_t = 25)]
    pub pr_limit: u8,

    /// Emit full snapshot JSON to stdout in addition to writing `--out`.
    #[arg(long)]
    pub json: bool,
}

/// Parses comma-separated stack aliases (`java`, `typescript`, `ts`, `python`, `py`, `watchlist`).
pub fn parse_stacks_csv(raw: &str) -> Result<Vec<StackKey>, String> {
    let mut stacks = Vec::new();
    for part in raw.split(',') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        let parsed = StackKey::from_slug(trimmed).ok_or_else(|| {
            format!("unknown stack \"{trimmed}\": expected java, typescript, python, or watchlist")
        })?;
        if !stacks.contains(&parsed) {
            stacks.push(parsed);
        }
    }

    if stacks.is_empty() {
        return Err("stack list must not be empty".to_string());
    }
    Ok(stacks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cli_subcommands_and_stack_aliases() {
        let parsed = Cli::try_parse_from([
            "openfire", "scan", "--stack", "ts,py", "--limit", "5", "--json",
        ])
        .expect("parse scan");
        assert!(matches!(
            parsed.command,
            Command::Scan(ScanArgs {
                limit: 5,
                json: true,
                ..
            })
        ));

        let stacks = parse_stacks_csv("ts, java, py").expect("parse stacks");
        assert_eq!(
            stacks,
            vec![StackKey::Typescript, StackKey::Java, StackKey::Python]
        );
        assert!(parse_stacks_csv("ruby").is_err());
    }
}
