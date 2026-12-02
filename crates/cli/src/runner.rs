use std::fs;
use std::path::Path;
use std::sync::Arc;

use openfire_core::{
    CandidateIssue, ConfigError, EnvOptions, GitHubClient, GitHubClientError, GitHubIssueDetail,
    PreCheckResult, StackKey, WatchtowerCategory, check_issue_eligibility, discover_candidates,
    export_merged_contributions, fetch_pull_request_watchtower, format_contributions_json,
    format_contributions_ts, generate_radar_snapshot_with_warnings, parse_issue_url,
    resolve_github_user, resolve_radar_config,
};
use serde::Serialize;

use crate::cli::{
    CheckArgs, Command, ExportFormat, ExportMergedArgs, PrsArgs, ScanArgs, SnapshotArgs,
    parse_stacks_csv,
};
use crate::output::{
    format_check_text, format_prs_text, format_scan_text, format_snapshot_summary_text,
};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ScanJsonOutput {
    scanned_count: usize,
    ready_issues: Vec<CandidateIssue>,
    filtered_out: Vec<CandidateIssue>,
    warnings: Vec<ScanWarningJson>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ScanWarningJson {
    scope: String,
    message: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CheckJsonOutput<'a> {
    issue: &'a GitHubIssueDetail,
    pre_check: &'a PreCheckResult,
}

/// Errors produced by CLI command execution.
#[derive(Debug)]
pub enum CliError {
    Config(ConfigError),
    GitHub(GitHubClientError),
    Io(std::io::Error),
    Serialization(serde_json::Error),
    InvalidArg(String),
}

impl std::fmt::Display for CliError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Config(err) => write!(f, "{err}"),
            Self::GitHub(err) => write!(f, "{err}"),
            Self::Io(err) => write!(f, "I/O error: {err}"),
            Self::Serialization(err) => write!(f, "JSON serialization error: {err}"),
            Self::InvalidArg(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for CliError {}

impl From<ConfigError> for CliError {
    fn from(value: ConfigError) -> Self {
        Self::Config(value)
    }
}

impl From<GitHubClientError> for CliError {
    fn from(value: GitHubClientError) -> Self {
        Self::GitHub(value)
    }
}

impl From<std::io::Error> for CliError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<serde_json::Error> for CliError {
    fn from(value: serde_json::Error) -> Self {
        Self::Serialization(value)
    }
}

/// Executes any parsed OpenFire CLI [`Command`] against the supplied [`GitHubClient`] and [`EnvOptions`].
pub async fn execute_command(
    command: Command,
    client: Arc<dyn GitHubClient>,
    env_opts: &EnvOptions,
) -> Result<String, CliError> {
    match command {
        Command::Scan(args) => run_scan(args, client, env_opts).await,
        Command::Check(args) => run_check(args, client.as_ref()).await,
        Command::Prs(args) => run_prs(args, client.as_ref(), env_opts).await,
        Command::ExportMerged(args) => run_export_merged(args, client.as_ref(), env_opts).await,
        Command::Snapshot(args) => run_snapshot(args, client, env_opts).await,
    }
}

async fn run_scan(
    args: ScanArgs,
    client: Arc<dyn GitHubClient>,
    env_opts: &EnvOptions,
) -> Result<String, CliError> {
    let stacks = resolve_requested_stacks(args.stack.as_deref(), args.watchlist_only)?;
    let resolved = resolve_radar_config(env_opts, None, false, None, stacks, args.limit)?;
    let report = discover_candidates(client, &resolved.config).await?;

    if args.json {
        let payload = ScanJsonOutput {
            scanned_count: report.scanned_count,
            ready_issues: report.ready_issues,
            filtered_out: report.filtered_out,
            warnings: report
                .warnings
                .into_iter()
                .map(|w| ScanWarningJson {
                    scope: w.scope,
                    message: w.message,
                })
                .collect(),
        };
        return Ok(format!("{}\n", serde_json::to_string_pretty(&payload)?));
    }

    Ok(format_scan_text(&report, args.show_filtered))
}

async fn run_check(args: CheckArgs, client: &dyn GitHubClient) -> Result<String, CliError> {
    let (owner, repo, number) = parse_issue_url(&args.target)?;
    let (issue, pre_check) = check_issue_eligibility(client, &owner, &repo, number).await?;

    if args.json {
        let payload = CheckJsonOutput {
            issue: &issue,
            pre_check: &pre_check,
        };
        return Ok(format!("{}\n", serde_json::to_string_pretty(&payload)?));
    }

    Ok(format_check_text(&issue, &pre_check))
}

async fn run_prs(
    args: PrsArgs,
    client: &dyn GitHubClient,
    env_opts: &EnvOptions,
) -> Result<String, CliError> {
    let author = resolve_github_user(env_opts, args.author.as_deref(), true)?
        .ok_or(ConfigError::MissingUser)?;

    let mut items = fetch_pull_request_watchtower(client, &author, args.limit).await?;
    if args.actionable {
        items.retain(|pr| pr.category == WatchtowerCategory::NeedsAction);
    }

    if args.json {
        return Ok(format!("{}\n", serde_json::to_string_pretty(&items)?));
    }

    Ok(format_prs_text(&author, &items))
}

async fn run_export_merged(
    args: ExportMergedArgs,
    client: &dyn GitHubClient,
    env_opts: &EnvOptions,
) -> Result<String, CliError> {
    let author = resolve_github_user(env_opts, args.author.as_deref(), true)?
        .ok_or(ConfigError::MissingUser)?;

    let items = export_merged_contributions(client, &author, args.limit).await?;
    let rendered = match args.format {
        ExportFormat::Ts => format_contributions_ts(&items),
        ExportFormat::Json => format!("{}\n", format_contributions_json(&items)?),
    };

    if let Some(out_path) = args.out {
        write_text_file(&out_path, &rendered)?;
        return Ok(format!(
            "Wrote {} merged contribution(s) for @{author} to {}\n",
            items.len(),
            out_path.display()
        ));
    }

    Ok(rendered)
}

async fn run_snapshot(
    args: SnapshotArgs,
    client: Arc<dyn GitHubClient>,
    env_opts: &EnvOptions,
) -> Result<String, CliError> {
    let stacks = resolve_requested_stacks(args.stack.as_deref(), args.watchlist_only)?;
    let resolved = resolve_radar_config(
        env_opts,
        args.author.as_deref(),
        false,
        None,
        stacks,
        args.limit,
    )?;

    let (snapshot, warnings) =
        generate_radar_snapshot_with_warnings(client, &resolved.config, args.pr_limit).await?;
    for warning in &warnings {
        eprintln!("warning [{}]: {}", warning.scope, warning.message);
    }
    let pretty_json = format!("{}\n", serde_json::to_string_pretty(&snapshot)?);
    write_text_file(&args.out, &pretty_json)?;

    if args.json {
        return Ok(pretty_json);
    }

    Ok(format_snapshot_summary_text(&args.out, &snapshot))
}

fn resolve_requested_stacks(
    raw_stack: Option<&str>,
    watchlist_only: bool,
) -> Result<Option<Vec<StackKey>>, CliError> {
    if watchlist_only {
        return Ok(Some(vec![StackKey::Watchlist]));
    }
    match raw_stack {
        Some(raw) => parse_stacks_csv(raw)
            .map(Some)
            .map_err(CliError::InvalidArg),
        None => Ok(None),
    }
}

fn write_text_file(path: &Path, content: &str) -> Result<(), std::io::Error> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, content)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    use openfire_core::MockGitHubClient;

    use super::*;

    struct TempDirGuard {
        path: PathBuf,
    }

    impl TempDirGuard {
        fn new(suffix: &str) -> Self {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            let dir = std::env::temp_dir().join(format!("openfire-cli-test-{suffix}-{unique}"));
            fs::create_dir_all(&dir).expect("create temp dir");
            Self { path: dir }
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn test_env_opts(author: Option<&str>) -> EnvOptions {
        let mut map = BTreeMap::new();
        map.insert(
            "GITHUB_TOKEN".to_string(),
            "mock-token-not-real".to_string(),
        );
        map.insert(
            "OPENFIRE_WATCHLIST".to_string(),
            "acme/open-ready,lockedcorp/collaborators-only".to_string(),
        );
        if let Some(handle) = author {
            map.insert("OPENFIRE_GITHUB_USER".to_string(), handle.to_string());
        }
        EnvOptions::from_map(map)
    }

    #[tokio::test]
    async fn check_and_scan_commands_work_with_json_and_text_output() {
        let mock = Arc::new(MockGitHubClient::with_canonical_fixtures());
        let opts = test_env_opts(None);

        let check_out = execute_command(
            Command::Check(CheckArgs {
                target: "https://github.com/acme/open-ready/issues/101".to_string(),
                json: true,
            }),
            Arc::clone(&mock) as Arc<dyn GitHubClient>,
            &opts,
        )
        .await
        .expect("check");
        let parsed_check: serde_json::Value = serde_json::from_str(&check_out).expect("json");
        assert_eq!(parsed_check["preCheck"]["verdict"], "ready");

        let scan_out = execute_command(
            Command::Scan(ScanArgs {
                stack: Some("typescript".to_string()),
                watchlist_only: false,
                limit: 10,
                show_filtered: true,
                json: false,
            }),
            Arc::clone(&mock) as Arc<dyn GitHubClient>,
            &opts,
        )
        .await
        .expect("scan");
        assert!(scan_out.contains("READY ISSUES:"));
        assert!(scan_out.contains("acme/open-ready#101"));
        assert!(scan_out.contains("FILTERED OUT (AUDIT):"));
        assert!(scan_out.contains("lockedcorp/collaborators-only#42"));
    }

    #[tokio::test]
    async fn prs_export_and_snapshot_commands_respect_actionable_and_out_paths() {
        let mock = Arc::new(MockGitHubClient::with_canonical_fixtures());
        let opts = test_env_opts(Some("test-contributor"));
        let temp = TempDirGuard::new("snapshot");

        let prs_out = execute_command(
            Command::Prs(PrsArgs {
                author: None,
                actionable: true,
                limit: 20,
                json: true,
            }),
            Arc::clone(&mock) as Arc<dyn GitHubClient>,
            &opts,
        )
        .await
        .expect("prs");
        let prs_json: serde_json::Value = serde_json::from_str(&prs_out).expect("prs json");
        let arr = prs_json.as_array().expect("array");
        assert_eq!(arr.len(), 2);
        assert!(arr.iter().all(|item| item["category"] == "needs_action"));

        let export_out = execute_command(
            Command::ExportMerged(ExportMergedArgs {
                author: None,
                format: ExportFormat::Ts,
                limit: 10,
                out: None,
            }),
            Arc::clone(&mock) as Arc<dyn GitHubClient>,
            &opts,
        )
        .await
        .expect("export ts");
        assert!(
            export_out
                .contains("export const openSourceContributions: OpenSourceContribution[] = [")
        );
        assert!(export_out.contains("\"prNumber\": 901"));

        let snap_path = temp.path.join("nested").join("snapshot.json");
        let snap_summary = execute_command(
            Command::Snapshot(SnapshotArgs {
                out: snap_path.clone(),
                author: None,
                stack: Some("ts".to_string()),
                watchlist_only: false,
                limit: 10,
                pr_limit: 20,
                json: false,
            }),
            Arc::clone(&mock) as Arc<dyn GitHubClient>,
            &opts,
        )
        .await
        .expect("snapshot");
        assert!(snap_summary.contains("Wrote OpenFire snapshot"));

        let written = fs::read_to_string(&snap_path).expect("read snapshot");
        let parsed_snap: serde_json::Value = serde_json::from_str(&written).expect("snapshot json");
        assert_eq!(parsed_snap["schemaVersion"], 1);
        assert_eq!(parsed_snap["author"], "test-contributor");
        assert_eq!(parsed_snap["summary"]["openPrsCount"], 5);
        assert_eq!(parsed_snap["summary"]["mergedExportCount"], 1);
    }

    #[tokio::test]
    async fn prs_fails_fast_when_author_is_unconfigured() {
        let mock = Arc::new(MockGitHubClient::with_canonical_fixtures());
        let opts = test_env_opts(None);

        let err = execute_command(
            Command::Prs(PrsArgs {
                author: None,
                actionable: false,
                limit: 10,
                json: false,
            }),
            mock,
            &opts,
        )
        .await
        .expect_err("missing author");

        assert!(matches!(err, CliError::Config(ConfigError::MissingUser)));
    }
}
