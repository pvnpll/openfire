use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use thiserror::Error;

use crate::types::{RadarConfig, StackKey, StackProfile};

/// Errors produced when required environment settings are missing or malformed.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ConfigError {
    #[error(
        "Missing required GITHUB_TOKEN environment variable. Set GITHUB_TOKEN in your environment or .env.local."
    )]
    MissingToken,

    #[error(
        "Missing required OPENFIRE_GITHUB_USER environment variable. Set OPENFIRE_GITHUB_USER in your environment or .env.local, or pass --author <handle>."
    )]
    MissingUser,

    #[error("Invalid GitHub username \"{0}\" in OPENFIRE_GITHUB_USER.")]
    InvalidUser(String),

    #[error("Invalid repository slug \"{0}\" in {1}. Expected \"owner/repo\".")]
    InvalidRepoSlug(String, String),
}

/// Default discovery stack presets supported by OpenFire.
pub const DEFAULT_STACK_PROFILES: &[StackProfile] = &[
    StackProfile {
        key: StackKey::Java,
        label: "Java / Spring / Maven",
        languages: &["java"],
        query_labels: &["bug", "good first issue", "help wanted"],
        min_created_days_ago: 21,
    },
    StackProfile {
        key: StackKey::Typescript,
        label: "TypeScript / React / Node",
        languages: &["typescript"],
        query_labels: &["bug", "good first issue", "help wanted"],
        min_created_days_ago: 21,
    },
    StackProfile {
        key: StackKey::Python,
        label: "Python / APIs / Tooling",
        languages: &["python"],
        query_labels: &["bug", "good first issue", "help wanted"],
        min_created_days_ago: 21,
    },
];

/// Default public OSS watchlist used when `OPENFIRE_WATCHLIST` is unset.
pub const DEFAULT_WATCHLIST: &[&str] = &[
    "apache/hop",
    "apache/opennlp",
    "apache/jmeter",
    "usebruno/bruno",
    "pgjdbc/pgjdbc",
    "yarnpkg/berry",
    "React95/React95",
    "nejib1/Free-LLM",
];

/// Options controlling how environment variables and `.env` files are loaded.
#[derive(Debug, Clone, Default)]
pub struct EnvOptions {
    pub env: Option<BTreeMap<String, String>>,
    pub cwd: Option<PathBuf>,
    pub load_env_files: bool,
}

impl EnvOptions {
    /// Reads configuration from process environment and `.env`/`.env.local` in the current working directory.
    #[must_use]
    pub fn from_process() -> Self {
        Self {
            env: None,
            cwd: None,
            load_env_files: true,
        }
    }

    /// Reads configuration exclusively from the supplied map without touching disk.
    #[must_use]
    pub fn from_map(env: BTreeMap<String, String>) -> Self {
        Self {
            env: Some(env),
            cwd: None,
            load_env_files: false,
        }
    }
}

/// Complete resolved runtime config including GitHub token and radar settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedRadarConfig {
    pub token: String,
    pub config: RadarConfig,
}

/// Parses `KEY=VALUE` lines from `.env` contents cleanly without shell evaluation.
#[must_use]
pub fn parse_dotenv(content: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();

    for raw_line in content.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        let normalized = trimmed
            .strip_prefix("export ")
            .map(str::trim_start)
            .unwrap_or(trimmed);

        let Some((raw_key, raw_val)) = normalized.split_once('=') else {
            continue;
        };

        let key = raw_key.trim();
        if !is_valid_env_key(key) {
            continue;
        }

        let value = parse_env_value(raw_val.trim());
        map.insert(key.to_string(), value);
    }

    map
}

fn is_valid_env_key(key: &str) -> bool {
    let mut chars = key.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn parse_env_value(raw: &str) -> String {
    if raw.len() >= 2
        && ((raw.starts_with('"') && raw.ends_with('"'))
            || (raw.starts_with('\'') && raw.ends_with('\'')))
    {
        return raw[1..raw.len() - 1].to_string();
    }

    if let Some(comment_idx) = raw.find(" #") {
        return raw[..comment_idx].trim().to_string();
    }

    raw.to_string()
}

/// Merges `.env` then `.env.local` (if enabled) and gives priority to `options.env` (or `std::env::vars()`).
#[must_use]
pub fn load_merged_env(options: &EnvOptions) -> BTreeMap<String, String> {
    let mut merged = BTreeMap::new();

    if options.load_env_files {
        let base_dir: PathBuf = match &options.cwd {
            Some(dir) => dir.clone(),
            None => std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
        };

        for filename in [".env", ".env.local"] {
            let path = base_dir.join(filename);
            if let Ok(contents) = fs::read_to_string(&path) {
                for (k, v) in parse_dotenv(&contents) {
                    merged.insert(k, v);
                }
            }
        }
    }

    match &options.env {
        Some(custom) => {
            for (k, v) in custom {
                merged.insert(k.clone(), v.clone());
            }
        }
        None => {
            for (k, v) in std::env::vars() {
                merged.insert(k, v);
            }
        }
    }

    merged
}

/// Resolves required `GITHUB_TOKEN` strictly from environment configuration.
pub fn resolve_github_token(options: &EnvOptions) -> Result<String, ConfigError> {
    let merged = load_merged_env(options);
    let token = merged
        .get("GITHUB_TOKEN")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());

    match token {
        Some(val) => Ok(val.to_string()),
        None => Err(ConfigError::MissingToken),
    }
}

/// Resolves the target GitHub handle strictly from override or env (`OPENFIRE_GITHUB_USER` / `GITHUB_USER`).
pub fn resolve_github_user(
    options: &EnvOptions,
    override_author: Option<&str>,
    required: bool,
) -> Result<Option<String>, ConfigError> {
    let merged = load_merged_env(options);

    let candidate = override_author
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            merged
                .get("OPENFIRE_GITHUB_USER")
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
        })
        .or_else(|| {
            merged
                .get("GITHUB_USER")
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
        });

    let Some(handle) = candidate else {
        if required {
            return Err(ConfigError::MissingUser);
        }
        return Ok(None);
    };

    if !is_valid_github_handle(handle) {
        return Err(ConfigError::InvalidUser(handle.to_string()));
    }

    Ok(Some(handle.to_string()))
}

fn is_valid_github_handle(handle: &str) -> bool {
    let len = handle.len();
    if len == 0 || len > 39 {
        return false;
    }
    if handle.starts_with('-') || handle.ends_with('-') || handle.contains("--") {
        return false;
    }
    handle
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Resolves watchlist repositories from override, `OPENFIRE_WATCHLIST`, or `DEFAULT_WATCHLIST`.
pub fn resolve_watchlist(
    options: &EnvOptions,
    override_watchlist: Option<&[String]>,
) -> Result<Vec<String>, ConfigError> {
    if let Some(items) = override_watchlist
        && !items.is_empty()
    {
        return validate_repo_slugs(items.iter().map(String::as_str), "overrideWatchlist");
    }

    let merged = load_merged_env(options);
    let Some(raw) = merged
        .get("OPENFIRE_WATCHLIST")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    else {
        return Ok(DEFAULT_WATCHLIST.iter().map(|s| (*s).to_string()).collect());
    };

    let entries: Vec<&str> = raw
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if entries.is_empty() {
        return Ok(DEFAULT_WATCHLIST.iter().map(|s| (*s).to_string()).collect());
    }

    validate_repo_slugs(entries, "OPENFIRE_WATCHLIST")
}

fn validate_repo_slugs<'a, I>(slugs: I, source: &str) -> Result<Vec<String>, ConfigError>
where
    I: IntoIterator<Item = &'a str>,
{
    let mut result = Vec::new();
    let mut seen = HashSet::new();

    for raw in slugs {
        let slug = raw.trim();
        if !is_valid_repo_slug(slug) {
            return Err(ConfigError::InvalidRepoSlug(
                slug.to_string(),
                source.to_string(),
            ));
        }
        let lower = slug.to_ascii_lowercase();
        if seen.insert(lower) {
            result.push(slug.to_string());
        }
    }

    Ok(result)
}

fn is_valid_repo_slug(slug: &str) -> bool {
    let Some((owner, repo)) = slug.split_once('/') else {
        return false;
    };
    !owner.is_empty()
        && !repo.is_empty()
        && !repo.contains('/')
        && owner
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
        && repo
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

/// Resolves complete runtime configuration from merged env and explicit overrides.
pub fn resolve_radar_config(
    options: &EnvOptions,
    override_author: Option<&str>,
    require_author: bool,
    override_watchlist: Option<&[String]>,
    stacks: Option<Vec<StackKey>>,
    max_issues_per_stack: usize,
) -> Result<ResolvedRadarConfig, ConfigError> {
    let merged = load_merged_env(options);
    let frozen_opts = EnvOptions::from_map(merged);

    let token = resolve_github_token(&frozen_opts)?;
    let github_user = resolve_github_user(&frozen_opts, override_author, require_author)?;
    let watchlist = resolve_watchlist(&frozen_opts, override_watchlist)?;

    let resolved_stacks = stacks.unwrap_or_else(|| {
        DEFAULT_STACK_PROFILES
            .iter()
            .map(|profile| profile.key)
            .collect()
    });

    Ok(ResolvedRadarConfig {
        token,
        config: RadarConfig {
            github_user,
            stacks: resolved_stacks,
            watchlist,
            max_issues_per_stack,
        },
    })
}

/// Utility helper returning whether any `.env` or `.env.local` exists in `cwd`.
#[must_use]
pub fn has_local_env_file(cwd: &Path) -> bool {
    cwd.join(".env").exists() || cwd.join(".env.local").exists()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDirGuard {
        path: PathBuf,
    }

    impl TempDirGuard {
        fn new(prefix: &str) -> Self {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_nanos();
            let path =
                std::env::temp_dir().join(format!("{prefix}-{}-{unique}", std::process::id()));
            fs::create_dir_all(&path).expect("create temp dir");
            Self { path }
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn parse_dotenv_handles_quotes_exports_and_comments() {
        let parsed = parse_dotenv(
            r#"
            # comment line
            GITHUB_TOKEN="tok_value_123"
            export OPENFIRE_GITHUB_USER='alice-dev'
            OPENFIRE_WATCHLIST=apache/hop, usebruno/bruno # inline comment
            "#,
        );

        assert_eq!(
            parsed.get("GITHUB_TOKEN").map(String::as_str),
            Some("tok_value_123")
        );
        assert_eq!(
            parsed.get("OPENFIRE_GITHUB_USER").map(String::as_str),
            Some("alice-dev")
        );
        assert_eq!(
            parsed.get("OPENFIRE_WATCHLIST").map(String::as_str),
            Some("apache/hop, usebruno/bruno")
        );
    }

    #[test]
    fn load_merged_env_precedence_shell_over_local_over_dotenv() {
        let dir = TempDirGuard::new("openfire-env");
        fs::write(
            dir.path.join(".env"),
            "GITHUB_TOKEN=from_env\nOPENFIRE_GITHUB_USER=from_env\n",
        )
        .expect("write .env");
        fs::write(
            dir.path.join(".env.local"),
            "GITHUB_TOKEN=from_local\nOPENFIRE_GITHUB_USER=from_local\n",
        )
        .expect("write .env.local");

        let mut shell = BTreeMap::new();
        shell.insert("OPENFIRE_GITHUB_USER".to_string(), "from_shell".to_string());

        let merged = load_merged_env(&EnvOptions {
            env: Some(shell),
            cwd: Some(dir.path.clone()),
            load_env_files: true,
        });

        assert_eq!(
            merged.get("GITHUB_TOKEN").map(String::as_str),
            Some("from_local")
        );
        assert_eq!(
            merged.get("OPENFIRE_GITHUB_USER").map(String::as_str),
            Some("from_shell")
        );
        assert!(has_local_env_file(&dir.path));
    }

    #[test]
    fn resolve_github_token_fails_fast_when_missing_or_blank() {
        let empty = EnvOptions::from_map(BTreeMap::new());
        assert_eq!(resolve_github_token(&empty), Err(ConfigError::MissingToken));

        let mut blank_map = BTreeMap::new();
        blank_map.insert("GITHUB_TOKEN".to_string(), "   ".to_string());
        assert_eq!(
            resolve_github_token(&EnvOptions::from_map(blank_map)),
            Err(ConfigError::MissingToken)
        );
    }

    #[test]
    fn resolve_github_user_requires_env_and_never_uses_hardcoded_handle() {
        let empty = EnvOptions::from_map(BTreeMap::new());
        assert_eq!(
            resolve_github_user(&empty, None, true),
            Err(ConfigError::MissingUser)
        );
        assert_eq!(resolve_github_user(&empty, None, false), Ok(None));

        let mut env = BTreeMap::new();
        env.insert("OPENFIRE_GITHUB_USER".to_string(), "octocat".to_string());
        let opts = EnvOptions::from_map(env);

        assert_eq!(
            resolve_github_user(&opts, None, true),
            Ok(Some("octocat".to_string()))
        );
        assert_eq!(
            resolve_github_user(&opts, Some("hubot"), true),
            Ok(Some("hubot".to_string()))
        );

        let mut bad = BTreeMap::new();
        bad.insert("OPENFIRE_GITHUB_USER".to_string(), "bad/handle".to_string());
        assert_eq!(
            resolve_github_user(&EnvOptions::from_map(bad), None, true),
            Err(ConfigError::InvalidUser("bad/handle".to_string()))
        );
    }

    #[test]
    fn resolve_watchlist_validates_and_deduplicates_slugs() {
        let empty = EnvOptions::from_map(BTreeMap::new());
        let default_list = resolve_watchlist(&empty, None).expect("default watchlist");
        assert_eq!(default_list.len(), DEFAULT_WATCHLIST.len());

        let mut custom = BTreeMap::new();
        custom.insert(
            "OPENFIRE_WATCHLIST".to_string(),
            "apache/hop, usebruno/bruno, apache/hop".to_string(),
        );
        let deduped =
            resolve_watchlist(&EnvOptions::from_map(custom), None).expect("custom watchlist");
        assert_eq!(deduped, vec!["apache/hop", "usebruno/bruno"]);

        let mut invalid = BTreeMap::new();
        invalid.insert(
            "OPENFIRE_WATCHLIST".to_string(),
            "missing-slash".to_string(),
        );
        assert_eq!(
            resolve_watchlist(&EnvOptions::from_map(invalid), None),
            Err(ConfigError::InvalidRepoSlug(
                "missing-slash".to_string(),
                "OPENFIRE_WATCHLIST".to_string()
            ))
        );
    }

    #[test]
    fn resolve_radar_config_wires_token_user_stacks_and_watchlist() {
        let mut env = BTreeMap::new();
        env.insert("GITHUB_TOKEN".to_string(), "tok_example".to_string());
        env.insert(
            "OPENFIRE_GITHUB_USER".to_string(),
            "contributor".to_string(),
        );

        let resolved = resolve_radar_config(&EnvOptions::from_map(env), None, true, None, None, 10)
            .expect("resolved config");

        assert_eq!(resolved.token, "tok_example");
        assert_eq!(resolved.config.github_user.as_deref(), Some("contributor"));
        assert_eq!(
            resolved.config.stacks,
            vec![StackKey::Java, StackKey::Typescript, StackKey::Python]
        );
        assert_eq!(resolved.config.max_issues_per_stack, 10);
    }
}
