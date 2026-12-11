use std::fmt;
use std::sync::Mutex;

use async_trait::async_trait;
use reqwest::header::{ACCEPT, AUTHORIZATION, HeaderMap, HeaderName, HeaderValue, USER_AGENT};
use reqwest::{Client, Method, StatusCode};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::github::client::GitHubClient;
use crate::github::error::GitHubClientError;
use crate::github::models::{
    AuthorMergedPrDetail, AuthorOpenPrDetail, GitHubComment, GitHubIssueDetail, GitHubPrSummary,
    GitHubRepoInfo, GitHubReviewSummary, IssueRef, PrQueryState, RepoFilesSnapshot,
};
use crate::github::rate_limit::{GitHubRateLimit, RetryPolicy, parse_retry_after_secs};
use crate::types::{CheckRunSummary, CompetingPr, IssueState, MergeableState, PrState};

const DEFAULT_API_BASE_URL: &str = "https://api.github.com";
const GITHUB_API_VERSION: &str = "2022-11-28";
const OPENFIRE_USER_AGENT: &str = "openfire-core/0.1.0";

/// Asynchronous REST + GraphQL GitHub API client powered by `reqwest`.
pub struct ReqwestGitHubClient {
    http: Client,
    base_url: String,
    token: String,
    retry_policy: RetryPolicy,
    last_rate_limit: Mutex<Option<GitHubRateLimit>>,
}

impl fmt::Debug for ReqwestGitHubClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReqwestGitHubClient")
            .field("base_url", &self.base_url)
            .field("token", &"[REDACTED]")
            .field("retry_policy", &self.retry_policy)
            .finish()
    }
}

impl ReqwestGitHubClient {
    /// Creates a client configured for `https://api.github.com` with default retries.
    pub fn new(token: impl Into<String>) -> Result<Self, GitHubClientError> {
        Self::with_options(token, DEFAULT_API_BASE_URL, RetryPolicy::default())
    }

    /// Creates a client targeting a custom base URL and retry policy (useful in tests).
    pub fn with_options(
        token: impl Into<String>,
        base_url: impl Into<String>,
        retry_policy: RetryPolicy,
    ) -> Result<Self, GitHubClientError> {
        let token = token.into().trim().to_string();
        if token.is_empty() {
            return Err(GitHubClientError::InvalidInput(
                "GitHub token must not be empty".to_string(),
            ));
        }

        let base_url = base_url.into().trim_end_matches('/').to_string();
        if base_url.is_empty() {
            return Err(GitHubClientError::InvalidInput(
                "GitHub base URL must not be empty".to_string(),
            ));
        }

        let http = Client::builder().build()?;
        Ok(Self {
            http,
            base_url,
            token,
            retry_policy,
            last_rate_limit: Mutex::new(None),
        })
    }

    fn endpoint(&self, path: &str) -> String {
        let normalized = path.trim_start_matches('/');
        format!("{}/{normalized}", self.base_url)
    }

    fn build_headers(&self) -> Result<HeaderMap, GitHubClientError> {
        let mut headers = HeaderMap::new();
        headers.insert(
            ACCEPT,
            HeaderValue::from_static("application/vnd.github+json"),
        );
        headers.insert(USER_AGENT, HeaderValue::from_static(OPENFIRE_USER_AGENT));
        headers.insert(
            HeaderName::from_static("x-github-api-version"),
            HeaderValue::from_static(GITHUB_API_VERSION),
        );
        let auth_value =
            HeaderValue::from_str(&format!("Bearer {}", self.token)).map_err(|err| {
                GitHubClientError::InvalidInput(format!("invalid token header: {err}"))
            })?;
        headers.insert(AUTHORIZATION, auth_value);
        Ok(headers)
    }

    fn record_rate_limit(&self, headers: &HeaderMap) {
        if let Some(parsed) = GitHubRateLimit::from_headers(headers)
            && let Ok(mut guard) = self.last_rate_limit.lock()
        {
            *guard = Some(parsed);
        }
    }

    async fn get_json<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
        resource: &str,
    ) -> Result<T, GitHubClientError> {
        let url = self.endpoint(path);
        let body = self
            .send_with_retry(Method::GET, &url, query, None, resource)
            .await?;
        serde_json::from_str(&body)
            .map_err(|err| GitHubClientError::Serialization(format!("{resource}: {err}")))
    }

    async fn post_graphql<T: DeserializeOwned>(
        &self,
        query: &str,
        variables: Value,
        resource: &str,
    ) -> Result<T, GitHubClientError> {
        let url = self.endpoint("/graphql");
        let payload = json!({
            "query": query,
            "variables": variables,
        });
        let raw = self
            .send_with_retry(Method::POST, &url, &[], Some(&payload), resource)
            .await?;
        let envelope: GraphQlResponse<T> = serde_json::from_str(&raw)
            .map_err(|err| GitHubClientError::Serialization(format!("{resource}: {err}")))?;

        if let Some(errors) = envelope.errors
            && !errors.is_empty()
        {
            let is_not_found = errors
                .iter()
                .any(|err| err.error_type.as_deref() == Some("NOT_FOUND"));
            let messages = errors
                .into_iter()
                .map(|err| err.message)
                .collect::<Vec<_>>()
                .join("; ");
            if is_not_found {
                return Err(GitHubClientError::NotFound {
                    resource: format!("{resource}: {messages}"),
                });
            }
            return Err(GitHubClientError::GraphQl(messages));
        }

        envelope.data.ok_or_else(|| {
            GitHubClientError::GraphQl(format!("missing `data` field in response for {resource}"))
        })
    }

    async fn send_with_retry(
        &self,
        method: Method,
        url: &str,
        query: &[(&str, String)],
        json_body: Option<&Value>,
        resource: &str,
    ) -> Result<String, GitHubClientError> {
        let mut attempt = 0_u32;
        loop {
            match self
                .send_once(method.clone(), url, query, json_body, resource)
                .await
            {
                Ok(text) => return Ok(text),
                Err(err) => {
                    if attempt < self.retry_policy.max_retries && err.is_retryable() {
                        let retry_after = match &err {
                            GitHubClientError::RateLimited {
                                retry_after_secs, ..
                            } => *retry_after_secs,
                            _ => None,
                        };
                        let delay = self.retry_policy.delay_for(attempt, retry_after);
                        attempt += 1;
                        tokio::time::sleep(delay).await;
                        continue;
                    }
                    return Err(err);
                }
            }
        }
    }

    async fn send_once(
        &self,
        method: Method,
        url: &str,
        query: &[(&str, String)],
        json_body: Option<&Value>,
        resource: &str,
    ) -> Result<String, GitHubClientError> {
        let headers = self.build_headers()?;
        let mut req = self.http.request(method, url).headers(headers);
        if !query.is_empty() {
            req = req.query(query);
        }
        if let Some(body) = json_body {
            req = req.json(body);
        }

        let response = req.send().await?;
        let status = response.status();
        let response_headers = response.headers().clone();
        self.record_rate_limit(&response_headers);

        let body_text = response.text().await?;
        if status.is_success() {
            return Ok(body_text);
        }

        Err(map_error_response(
            status,
            &response_headers,
            &body_text,
            resource,
        ))
    }
}

#[async_trait]
impl GitHubClient for ReqwestGitHubClient {
    async fn search_issues(
        &self,
        query: &str,
        per_page: u8,
    ) -> Result<Vec<GitHubIssueDetail>, GitHubClientError> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Err(GitHubClientError::InvalidInput(
                "issue search query must not be empty".to_string(),
            ));
        }

        let search_query = if trimmed.contains("sort:") {
            trimmed.to_string()
        } else {
            format!("{trimmed} sort:updated-desc")
        };
        let first = i64::from(per_page.clamp(1, 50));
        let data: IssueSearchGraphQlData = self
            .post_graphql(
                SEARCH_ISSUES_QUERY,
                json!({
                    "query": search_query,
                    "first": first,
                }),
                "search_issues",
            )
            .await?;

        Ok(data
            .search
            .nodes
            .into_iter()
            .flatten()
            .filter_map(|node| match node {
                IssueSearchNode::Issue(issue) => Some(map_graphql_issue(*issue)),
                IssueSearchNode::Other => None,
            })
            .collect())
    }

    async fn get_repo_info(
        &self,
        owner: &str,
        repo: &str,
    ) -> Result<GitHubRepoInfo, GitHubClientError> {
        validate_repo_segments(owner, repo)?;
        let path = format!("/repos/{owner}/{repo}");
        let raw: RestRepoResponse = self
            .get_json(&path, &[], &format!("repo:{owner}/{repo}"))
            .await?;

        Ok(GitHubRepoInfo {
            full_name: raw.full_name,
            html_url: raw.html_url,
            description: raw.description,
            stargazers_count: raw.stargazers_count,
            language: raw.language,
            license_spdx: raw.license.and_then(|l| l.spdx_id),
            archived: raw.archived,
            disabled: raw.disabled,
            pushed_at: raw.pushed_at,
            pull_request_creation_policy: raw
                .pull_request_creation_policy
                .map(|p| p.to_ascii_lowercase()),
        })
    }

    async fn get_repo_files(
        &self,
        owner: &str,
        repo: &str,
    ) -> Result<RepoFilesSnapshot, GitHubClientError> {
        validate_repo_segments(owner, repo)?;
        let data: RepoFilesGraphQlData = self
            .post_graphql(
                REPO_FILES_QUERY,
                json!({ "owner": owner, "name": repo }),
                &format!("repo_files:{owner}/{repo}"),
            )
            .await?;

        let Some(repository) = data.repository else {
            return Err(GitHubClientError::NotFound {
                resource: format!("{owner}/{repo}"),
            });
        };

        let contributing_md = first_non_empty_blob([
            repository.contributing_root,
            repository.contributing_lower,
            repository.contributing_github,
        ]);

        let pr_template = first_non_empty_blob([
            repository.pr_template_github_lower,
            repository.pr_template_github_upper,
            repository.pr_template_root_upper,
        ]);

        let issue_templates = repository
            .issue_templates_dir
            .and_then(|dir| dir.entries)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|entry| {
                let text = entry.object.and_then(|obj| obj.text)?;
                if text.trim().is_empty() {
                    None
                } else {
                    Some((entry.name, text))
                }
            })
            .collect();

        let agent_docs = collect_non_empty_named_blobs([
            ("AGENTS.md", repository.agents_root),
            ("agents.md", repository.agents_lower),
            (".github/AGENTS.md", repository.agents_github),
            ("CLAUDE.md", repository.claude_root),
            (".github/CLAUDE.md", repository.claude_github),
            ("AI_POLICY.md", repository.ai_policy_root),
            (".github/AI_POLICY.md", repository.ai_policy_github),
            ("CONTRIBUTING_AI.md", repository.contributing_ai_root),
            (
                ".github/CONTRIBUTING_AI.md",
                repository.contributing_ai_github,
            ),
        ]);

        Ok(RepoFilesSnapshot {
            contributing_md,
            pr_template,
            issue_templates,
            agent_docs,
        })
    }

    async fn get_issue(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
    ) -> Result<GitHubIssueDetail, GitHubClientError> {
        validate_repo_segments(owner, repo)?;
        if number == 0 {
            return Err(GitHubClientError::InvalidInput(
                "issue number must be >= 1".to_string(),
            ));
        }

        let path = format!("/repos/{owner}/{repo}/issues/{number}");
        let raw: RestIssueItem = self
            .get_json(&path, &[], &format!("issue:{owner}/{repo}#{number}"))
            .await?;

        if raw.pull_request.is_some() {
            return Err(GitHubClientError::InvalidInput(format!(
                "{owner}/{repo}#{number} is a pull request, not an issue"
            )));
        }

        Ok(GitHubIssueDetail {
            repo: format!("{owner}/{repo}"),
            number: raw.number,
            title: raw.title,
            html_url: raw.html_url,
            state: map_issue_state(&raw.state),
            author: raw.user.map_or_else(String::new, |u| u.login),
            assignees: raw.assignees.into_iter().map(|a| a.login).collect(),
            labels: raw.labels.into_iter().map(|l| l.name).collect(),
            body: raw.body.unwrap_or_default(),
            created_at: raw.created_at,
            updated_at: raw.updated_at,
            comments_count: raw.comments,
        })
    }

    async fn list_issue_comments(
        &self,
        owner: &str,
        repo: &str,
        number: u64,
    ) -> Result<Vec<GitHubComment>, GitHubClientError> {
        validate_repo_segments(owner, repo)?;
        if number == 0 {
            return Err(GitHubClientError::InvalidInput(
                "issue number must be >= 1".to_string(),
            ));
        }

        let path = format!("/repos/{owner}/{repo}/issues/{number}/comments");
        let params = [("per_page", "100".to_string())];
        let items: Vec<RestCommentItem> = self
            .get_json(
                &path,
                &params,
                &format!("issue_comments:{owner}/{repo}#{number}"),
            )
            .await?;

        Ok(items.into_iter().map(map_rest_comment).collect())
    }

    async fn list_linked_prs(
        &self,
        owner: &str,
        repo: &str,
        issue_number: u64,
    ) -> Result<Vec<CompetingPr>, GitHubClientError> {
        validate_repo_segments(owner, repo)?;
        if issue_number == 0 {
            return Err(GitHubClientError::InvalidInput(
                "issue number must be >= 1".to_string(),
            ));
        }

        let data: LinkedPrsGraphQlData = self
            .post_graphql(
                LINKED_PRS_QUERY,
                json!({
                    "owner": owner,
                    "name": repo,
                    "number": issue_number as i64,
                }),
                &format!("linked_prs:{owner}/{repo}#{issue_number}"),
            )
            .await?;

        let Some(issue) = data.repository.and_then(|r| r.issue) else {
            return Ok(Vec::new());
        };

        let mut linked = Vec::new();
        let mut seen = std::collections::HashSet::new();

        for node in issue
            .timeline_items
            .map(|t| t.nodes)
            .unwrap_or_default()
            .into_iter()
            .flatten()
        {
            let pr_and_source = match node {
                TimelineItemNode::CrossReferencedEvent { source } => {
                    source.map(|pr| (pr, "timeline_cross_reference".to_string()))
                }
                TimelineItemNode::ConnectedEvent { subject } => {
                    subject.map(|pr| (pr, "timeline_connected".to_string()))
                }
                TimelineItemNode::Other => None,
            };

            if let Some((TimelinePrSource::PullRequest(pr), source)) = pr_and_source
                && seen.insert(pr.number)
            {
                linked.push(CompetingPr {
                    number: pr.number,
                    title: pr.title,
                    state: map_graphql_pr_state(&pr.state),
                    author: pr.author.map_or_else(String::new, |a| a.login),
                    url: pr.url,
                    source,
                });
            }
        }

        Ok(linked)
    }

    async fn search_repo_prs(
        &self,
        owner: &str,
        repo: &str,
        query: &str,
        state: PrQueryState,
        per_page: u8,
    ) -> Result<Vec<GitHubPrSummary>, GitHubClientError> {
        validate_repo_segments(owner, repo)?;
        let state_clause = match state {
            PrQueryState::Open => " is:open",
            PrQueryState::Closed => " is:closed",
            PrQueryState::All => "",
        };
        let full_query = if query.trim().is_empty() {
            format!("repo:{owner}/{repo} is:pr{state_clause} sort:updated-desc")
        } else {
            format!(
                "repo:{owner}/{repo} is:pr{state_clause} {} sort:updated-desc",
                query.trim()
            )
        };

        let first = i64::from(per_page.clamp(1, 50));
        let data: RepoPrSearchGraphQlData = self
            .post_graphql(
                SEARCH_REPO_PRS_QUERY,
                json!({
                    "query": full_query,
                    "first": first,
                }),
                &format!("search_repo_prs:{owner}/{repo}"),
            )
            .await?;

        let repo_full = format!("{owner}/{repo}");
        Ok(data
            .search
            .nodes
            .into_iter()
            .flatten()
            .filter_map(|node| match node {
                RepoPrSearchNode::PullRequest(pr) => Some(map_graphql_search_pr(&repo_full, *pr)),
                RepoPrSearchNode::Other => None,
            })
            .collect())
    }

    async fn list_repo_prs(
        &self,
        owner: &str,
        repo: &str,
        state: PrQueryState,
        per_page: u8,
    ) -> Result<Vec<GitHubPrSummary>, GitHubClientError> {
        validate_repo_segments(owner, repo)?;
        let path = format!("/repos/{owner}/{repo}/pulls");
        let page_size = per_page.clamp(1, 100);
        let params = [
            ("state", state.as_rest_param().to_string()),
            ("sort", "updated".to_string()),
            ("direction", "desc".to_string()),
            ("per_page", page_size.to_string()),
        ];

        let items: Vec<RestPullItem> = self
            .get_json(&path, &params, &format!("repo_prs:{owner}/{repo}"))
            .await?;

        let repo_full = format!("{owner}/{repo}");
        Ok(items
            .into_iter()
            .map(|item| map_rest_pull(&repo_full, item))
            .collect())
    }

    async fn list_pr_comments(
        &self,
        owner: &str,
        repo: &str,
        pr_number: u64,
    ) -> Result<Vec<GitHubComment>, GitHubClientError> {
        validate_repo_segments(owner, repo)?;
        if pr_number == 0 {
            return Err(GitHubClientError::InvalidInput(
                "pull request number must be >= 1".to_string(),
            ));
        }

        let path = format!("/repos/{owner}/{repo}/issues/{pr_number}/comments");
        let params = [("per_page", "100".to_string())];
        let items: Vec<RestCommentItem> = self
            .get_json(
                &path,
                &params,
                &format!("pr_comments:{owner}/{repo}#{pr_number}"),
            )
            .await?;

        Ok(items.into_iter().map(map_rest_comment).collect())
    }

    async fn list_author_open_prs(
        &self,
        author: &str,
        limit: u8,
    ) -> Result<Vec<AuthorOpenPrDetail>, GitHubClientError> {
        let trimmed = author.trim();
        if trimmed.is_empty() {
            return Err(GitHubClientError::InvalidInput(
                "GitHub author handle must not be empty".to_string(),
            ));
        }

        let search_query = format!("is:pr is:open author:{trimmed}");
        let first = i64::from(limit.clamp(1, 50));
        let data: AuthorOpenPrsGraphQlData = self
            .post_graphql(
                AUTHOR_OPEN_PRS_QUERY,
                json!({
                    "query": search_query,
                    "first": first,
                }),
                &format!("author_open_prs:{trimmed}"),
            )
            .await?;

        let prs = data
            .search
            .nodes
            .into_iter()
            .flatten()
            .filter_map(|node| match node {
                OpenPrSearchNode::PullRequest(pr) => Some(map_graphql_open_pr(*pr)),
                OpenPrSearchNode::Other => None,
            })
            .collect();

        Ok(prs)
    }

    async fn list_author_merged_prs(
        &self,
        author: &str,
        limit: u8,
    ) -> Result<Vec<AuthorMergedPrDetail>, GitHubClientError> {
        let trimmed = author.trim();
        if trimmed.is_empty() {
            return Err(GitHubClientError::InvalidInput(
                "GitHub author handle must not be empty".to_string(),
            ));
        }

        let search_query = format!("is:pr is:merged author:{trimmed}");
        let first = i64::from(limit.clamp(1, 50));
        let data: AuthorMergedPrsGraphQlData = self
            .post_graphql(
                AUTHOR_MERGED_PRS_QUERY,
                json!({
                    "query": search_query,
                    "first": first,
                }),
                &format!("author_merged_prs:{trimmed}"),
            )
            .await?;

        let prs = data
            .search
            .nodes
            .into_iter()
            .flatten()
            .filter_map(|node| match node {
                MergedPrSearchNode::PullRequest(pr) => Some(map_graphql_merged_pr(*pr)),
                MergedPrSearchNode::Other => None,
            })
            .collect();

        Ok(prs)
    }

    fn last_rate_limit(&self) -> Option<GitHubRateLimit> {
        self.last_rate_limit
            .lock()
            .ok()
            .and_then(|guard| guard.clone())
    }
}

fn validate_repo_segments(owner: &str, repo: &str) -> Result<(), GitHubClientError> {
    if !is_safe_segment(owner) || !is_safe_segment(repo) {
        return Err(GitHubClientError::InvalidInput(format!(
            "invalid repository owner/name: {owner}/{repo}"
        )));
    }
    Ok(())
}

fn is_safe_segment(segment: &str) -> bool {
    !segment.is_empty()
        && !segment.contains('/')
        && !segment.contains('\\')
        && !segment.contains("..")
        && !segment.chars().any(char::is_whitespace)
}

fn map_error_response(
    status: StatusCode,
    headers: &HeaderMap,
    body_text: &str,
    resource: &str,
) -> GitHubClientError {
    let message = extract_api_message(body_text).unwrap_or_else(|| status.to_string());
    let rate_limit = GitHubRateLimit::from_headers(headers);
    let reset_epoch = rate_limit.as_ref().and_then(|r| r.reset_epoch);
    let retry_after_secs = parse_retry_after_secs(headers);

    match status.as_u16() {
        401 => GitHubClientError::Unauthorized,
        403 | 429 => GitHubClientError::RateLimited {
            status: status.as_u16(),
            retry_after_secs,
            reset_epoch,
            message,
        },
        404 => GitHubClientError::NotFound {
            resource: resource.to_string(),
        },
        400 | 422 => GitHubClientError::InvalidInput(format!("HTTP {status}: {message}")),
        code if code >= 500 => GitHubClientError::ServerError {
            status: code,
            message,
        },
        code => {
            GitHubClientError::InvalidInput(format!("GitHub HTTP {code} on {resource}: {message}"))
        }
    }
}

fn extract_api_message(body_text: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct ApiErrorBody {
        message: Option<String>,
    }

    serde_json::from_str::<ApiErrorBody>(body_text)
        .ok()
        .and_then(|parsed| parsed.message)
        .filter(|m| !m.trim().is_empty())
        .or_else(|| {
            let trimmed = body_text.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.chars().take(240).collect())
            }
        })
}

fn map_graphql_issue(raw: GraphQlSearchIssueNode) -> GitHubIssueDetail {
    GitHubIssueDetail {
        repo: raw.repository.name_with_owner,
        number: raw.number,
        title: raw.title,
        html_url: raw.url,
        state: map_issue_state(&raw.state),
        author: raw.author.map_or_else(String::new, |a| a.login),
        assignees: raw
            .assignees
            .nodes
            .into_iter()
            .flatten()
            .map(|a| a.login)
            .collect(),
        labels: raw
            .labels
            .nodes
            .into_iter()
            .flatten()
            .map(|l| l.name)
            .collect(),
        body: raw.body,
        created_at: raw.created_at,
        updated_at: raw.updated_at,
        comments_count: raw.comments.total_count,
    }
}

fn map_rest_comment(raw: RestCommentItem) -> GitHubComment {
    let (author, is_bot) = match raw.user {
        Some(u) => (u.login, u.user_type.as_deref() == Some("Bot")),
        None => (String::new(), false),
    };
    GitHubComment {
        author,
        author_association: raw.author_association,
        is_bot,
        created_at: raw.created_at,
        body: raw.body.unwrap_or_default(),
        html_url: raw.html_url,
    }
}

fn map_rest_pull(repo_full: &str, raw: RestPullItem) -> GitHubPrSummary {
    let (author, is_bot) = match raw.user {
        Some(u) => (u.login, u.user_type.as_deref() == Some("Bot")),
        None => (String::new(), false),
    };
    let state = if raw.merged_at.is_some() {
        PrState::Merged
    } else if raw.state.eq_ignore_ascii_case("open") {
        PrState::Open
    } else {
        PrState::Closed
    };

    GitHubPrSummary {
        repo: repo_full.to_string(),
        number: raw.number,
        title: raw.title,
        html_url: raw.html_url,
        state,
        author,
        is_bot,
        is_draft: raw.draft,
        created_at: raw.created_at,
        updated_at: raw.updated_at,
        merged_at: raw.merged_at,
        body: raw.body.unwrap_or_default(),
    }
}

fn map_graphql_search_pr(repo_full: &str, raw: GraphQlSearchPrNode) -> GitHubPrSummary {
    let (author, is_bot) = match raw.author {
        Some(a) => (a.login, a.actor_type.as_deref() == Some("Bot")),
        None => (String::new(), false),
    };
    let state = if raw.merged_at.is_some() {
        PrState::Merged
    } else {
        map_graphql_pr_state(&raw.state)
    };

    GitHubPrSummary {
        repo: repo_full.to_string(),
        number: raw.number,
        title: raw.title,
        html_url: raw.url,
        state,
        author,
        is_bot,
        is_draft: raw.is_draft,
        created_at: raw.created_at,
        updated_at: raw.updated_at,
        merged_at: raw.merged_at,
        body: raw.body,
    }
}

fn map_issue_state(raw: &str) -> IssueState {
    if raw.eq_ignore_ascii_case("open") {
        IssueState::Open
    } else {
        IssueState::Closed
    }
}

fn map_graphql_pr_state(raw: &str) -> PrState {
    match raw.to_ascii_uppercase().as_str() {
        "OPEN" => PrState::Open,
        "MERGED" => PrState::Merged,
        _ => PrState::Closed,
    }
}

fn map_mergeable_state(raw: Option<&str>) -> MergeableState {
    match raw.map(str::to_ascii_uppercase).as_deref() {
        Some("MERGEABLE") => MergeableState::Mergeable,
        Some("CONFLICTING") => MergeableState::Conflicting,
        _ => MergeableState::Unknown,
    }
}

fn first_non_empty_blob<const N: usize>(
    candidates: [Option<GraphQlBlobObject>; N],
) -> Option<String> {
    candidates
        .into_iter()
        .flatten()
        .filter_map(|blob| blob.text)
        .find(|text| !text.trim().is_empty())
}

fn collect_non_empty_named_blobs<const N: usize>(
    candidates: [(&str, Option<GraphQlBlobObject>); N],
) -> Vec<(String, String)> {
    let mut docs = Vec::new();
    let mut seen_lower = std::collections::HashSet::new();
    for (name, blob) in candidates {
        let Some(text) = blob.and_then(|b| b.text) else {
            continue;
        };
        if text.trim().is_empty() {
            continue;
        }
        if seen_lower.insert(name.to_ascii_lowercase()) {
            docs.push((name.to_string(), text));
        }
    }
    docs
}

fn map_graphql_open_pr(pr: GraphQlOpenPrNode) -> AuthorOpenPrDetail {
    let head_commit = pr
        .commits
        .nodes
        .into_iter()
        .flatten()
        .next()
        .map(|c| c.commit);
    let head_ref_oid = head_commit
        .as_ref()
        .map(|c| c.oid.clone())
        .unwrap_or_default();

    let mut check_runs = Vec::new();
    let mut actions_runs = Vec::new();

    if let Some(commit) = head_commit {
        if let Some(rollup) = commit.status_check_rollup {
            for ctx in rollup.contexts.nodes.into_iter().flatten() {
                match ctx {
                    StatusContextNode::CheckRun {
                        name,
                        status,
                        conclusion,
                        details_url,
                    } => {
                        check_runs.push(CheckRunSummary {
                            name,
                            status,
                            conclusion,
                            url: details_url,
                        });
                    }
                    StatusContextNode::StatusContext {
                        context,
                        state,
                        target_url,
                    } => {
                        check_runs.push(CheckRunSummary {
                            name: context,
                            status: "COMPLETED".to_string(),
                            conclusion: Some(state),
                            url: target_url,
                        });
                    }
                    StatusContextNode::Other => {}
                }
            }
        }

        if let Some(suites) = commit.check_suites {
            for suite in suites.nodes.into_iter().flatten() {
                let app_name = suite.app.map(|a| a.name).unwrap_or_default();
                if let Some(workflow_run) = suite.workflow_run {
                    let wf_name = workflow_run
                        .workflow
                        .map(|w| w.name)
                        .filter(|n| !n.trim().is_empty())
                        .unwrap_or_else(|| app_name.clone());

                    let suite_checks = suite.check_runs.map(|cr| cr.nodes).unwrap_or_default();
                    let derived_conclusion = suite_checks
                        .iter()
                        .flatten()
                        .find_map(|c| c.conclusion.clone());
                    let derived_status = suite_checks
                        .iter()
                        .flatten()
                        .map(|c| c.status.clone())
                        .next()
                        .unwrap_or_else(|| "COMPLETED".to_string());

                    actions_runs.push(CheckRunSummary {
                        name: wf_name,
                        status: derived_status,
                        conclusion: derived_conclusion,
                        url: workflow_run.url,
                    });
                }
            }
        }
    }

    let unresolved_threads = pr
        .review_threads
        .map(|t| {
            t.nodes
                .into_iter()
                .flatten()
                .filter(|thread| !thread.is_resolved)
                .count() as u32
        })
        .unwrap_or(0);

    let latest_reviews = pr
        .latest_reviews
        .map(|r| {
            r.nodes
                .into_iter()
                .flatten()
                .map(|rev| GitHubReviewSummary {
                    author: rev.author.map_or_else(String::new, |a| a.login),
                    state: rev.state,
                    submitted_at: rev.submitted_at.unwrap_or_default(),
                    commit_oid: rev.commit.map(|c| c.oid),
                })
                .collect()
        })
        .unwrap_or_default();

    AuthorOpenPrDetail {
        repo: pr.repository.name_with_owner,
        number: pr.number,
        title: pr.title,
        url: pr.url,
        is_draft: pr.is_draft,
        created_at: pr.created_at,
        updated_at: pr.updated_at,
        head_ref_oid,
        mergeable: map_mergeable_state(pr.mergeable.as_deref()),
        merge_state_status: pr
            .merge_state_status
            .unwrap_or_else(|| "UNKNOWN".to_string()),
        review_decision: pr.review_decision,
        unresolved_threads,
        latest_reviews,
        check_runs,
        actions_runs,
    }
}

fn map_graphql_merged_pr(pr: GraphQlMergedPrNode) -> AuthorMergedPrDetail {
    let mut approvers = Vec::new();
    let mut seen_approvers = std::collections::HashSet::new();
    for rev in pr
        .reviews
        .map(|r| r.nodes)
        .unwrap_or_default()
        .into_iter()
        .flatten()
    {
        if let Some(login) = rev.author.map(|a| a.login)
            && seen_approvers.insert(login.clone())
        {
            approvers.push(login);
        }
    }

    AuthorMergedPrDetail {
        repo: pr.repository.name_with_owner,
        repo_url: pr.repository.url,
        repo_description: pr.repository.description,
        primary_language: pr.repository.primary_language.map(|l| l.name),
        license_spdx: pr.repository.license_info.and_then(|l| l.spdx_id),
        number: pr.number,
        title: pr.title,
        url: pr.url,
        body: pr.body,
        created_at: pr.created_at,
        merged_at: pr.merged_at.unwrap_or_default(),
        merged_by: pr.merged_by.map(|u| u.login),
        merge_commit_oid: pr.merge_commit.map(|c| c.oid).unwrap_or_default(),
        closing_issues: pr
            .closing_issues_references
            .map(|c| c.nodes)
            .unwrap_or_default()
            .into_iter()
            .flatten()
            .map(|issue| IssueRef {
                number: issue.number,
                title: issue.title,
                url: issue.url,
            })
            .collect(),
        additions: pr.additions,
        deletions: pr.deletions,
        changed_files: pr.changed_files,
        files: pr
            .files
            .map(|f| f.nodes)
            .unwrap_or_default()
            .into_iter()
            .flatten()
            .map(|f| f.path)
            .collect(),
        approvers,
    }
}

const REPO_FILES_QUERY: &str = r#"
query RepoFiles($owner: String!, $name: String!) {
  repository(owner: $owner, name: $name) {
    contributingRoot: object(expression: "HEAD:CONTRIBUTING.md") { ... on Blob { text } }
    contributingLower: object(expression: "HEAD:contributing.md") { ... on Blob { text } }
    contributingGithub: object(expression: "HEAD:.github/CONTRIBUTING.md") { ... on Blob { text } }
    prTemplateGithubLower: object(expression: "HEAD:.github/pull_request_template.md") { ... on Blob { text } }
    prTemplateGithubUpper: object(expression: "HEAD:.github/PULL_REQUEST_TEMPLATE.md") { ... on Blob { text } }
    prTemplateRootUpper: object(expression: "HEAD:PULL_REQUEST_TEMPLATE.md") { ... on Blob { text } }
    agentsRoot: object(expression: "HEAD:AGENTS.md") { ... on Blob { text } }
    agentsLower: object(expression: "HEAD:agents.md") { ... on Blob { text } }
    agentsGithub: object(expression: "HEAD:.github/AGENTS.md") { ... on Blob { text } }
    claudeRoot: object(expression: "HEAD:CLAUDE.md") { ... on Blob { text } }
    claudeGithub: object(expression: "HEAD:.github/CLAUDE.md") { ... on Blob { text } }
    aiPolicyRoot: object(expression: "HEAD:AI_POLICY.md") { ... on Blob { text } }
    aiPolicyGithub: object(expression: "HEAD:.github/AI_POLICY.md") { ... on Blob { text } }
    contributingAiRoot: object(expression: "HEAD:CONTRIBUTING_AI.md") { ... on Blob { text } }
    contributingAiGithub: object(expression: "HEAD:.github/CONTRIBUTING_AI.md") { ... on Blob { text } }
    issueTemplatesDir: object(expression: "HEAD:.github/ISSUE_TEMPLATE") {
      ... on Tree {
        entries {
          name
          object { ... on Blob { text } }
        }
      }
    }
  }
}
"#;

const LINKED_PRS_QUERY: &str = r#"
query LinkedPrs($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    issue(number: $number) {
      timelineItems(itemTypes: [CROSS_REFERENCED_EVENT, CONNECTED_EVENT], first: 50) {
        nodes {
          __typename
          ... on CrossReferencedEvent {
            source {
              __typename
              ... on PullRequest {
                number
                title
                state
                url
                author { login }
              }
            }
          }
          ... on ConnectedEvent {
            subject {
              __typename
              ... on PullRequest {
                number
                title
                state
                url
                author { login }
              }
            }
          }
        }
      }
    }
  }
}
"#;

const AUTHOR_OPEN_PRS_QUERY: &str = r#"
query AuthorOpenPrs($query: String!, $first: Int!) {
  search(query: $query, type: ISSUE, first: $first) {
    nodes {
      __typename
      ... on PullRequest {
        repository { nameWithOwner }
        number
        title
        url
        isDraft
        createdAt
        updatedAt
        mergeable
        mergeStateStatus
        reviewDecision
        reviewThreads(first: 100) {
          nodes { isResolved }
        }
        latestReviews(first: 20) {
          nodes {
            author { login }
            state
            submittedAt
            commit { oid }
          }
        }
        commits(last: 1) {
          nodes {
            commit {
              oid
              statusCheckRollup {
                contexts(first: 50) {
                  nodes {
                    __typename
                    ... on CheckRun {
                      name
                      status
                      conclusion
                      detailsUrl
                    }
                    ... on StatusContext {
                      context
                      state
                      targetUrl
                    }
                  }
                }
              }
              checkSuites(first: 30) {
                nodes {
                  app { name }
                  workflowRun {
                    url
                    workflow { name }
                  }
                  checkRuns(first: 30) {
                    nodes {
                      name
                      status
                      conclusion
                    }
                  }
                }
              }
            }
          }
        }
      }
    }
  }
}
"#;

const AUTHOR_MERGED_PRS_QUERY: &str = r#"
query AuthorMergedPrs($query: String!, $first: Int!) {
  search(query: $query, type: ISSUE, first: $first) {
    nodes {
      __typename
      ... on PullRequest {
        repository {
          nameWithOwner
          url
          description
          primaryLanguage { name }
          licenseInfo { spdxId }
        }
        number
        title
        url
        body
        createdAt
        mergedAt
        mergedBy { login }
        mergeCommit { oid }
        closingIssuesReferences(first: 10) {
          nodes {
            number
            title
            url
          }
        }
        additions
        deletions
        changedFiles
        files(first: 50) {
          nodes { path }
        }
        reviews(first: 30, states: [APPROVED]) {
          nodes {
            author { login }
          }
        }
      }
    }
  }
}
"#;

const SEARCH_ISSUES_QUERY: &str = r#"
query SearchIssues($query: String!, $first: Int!) {
  search(query: $query, type: ISSUE, first: $first) {
    nodes {
      __typename
      ... on Issue {
        repository { nameWithOwner }
        number
        title
        url
        state
        author { login }
        assignees(first: 10) { nodes { login } }
        labels(first: 20) { nodes { name } }
        body
        createdAt
        updatedAt
        comments { totalCount }
      }
    }
  }
}
"#;

const SEARCH_REPO_PRS_QUERY: &str = r#"
query SearchRepoPrs($query: String!, $first: Int!) {
  search(query: $query, type: ISSUE, first: $first) {
    nodes {
      __typename
      ... on PullRequest {
        number
        title
        url
        state
        isDraft
        createdAt
        updatedAt
        mergedAt
        body
        author {
          __typename
          login
        }
      }
    }
  }
}
"#;

#[derive(Deserialize)]
struct IssueSearchGraphQlData {
    search: IssueSearchConnection,
}

#[derive(Deserialize)]
struct IssueSearchConnection {
    nodes: Vec<Option<IssueSearchNode>>,
}

#[derive(Deserialize)]
#[serde(tag = "__typename")]
enum IssueSearchNode {
    Issue(Box<GraphQlSearchIssueNode>),
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphQlSearchIssueNode {
    repository: GraphQlRepoName,
    number: u64,
    title: String,
    url: String,
    state: String,
    author: Option<GraphQlActor>,
    assignees: GraphQlAssigneeConnection,
    labels: GraphQlLabelConnection,
    body: String,
    created_at: String,
    updated_at: String,
    comments: GraphQlTotalCount,
}

#[derive(Deserialize)]
struct GraphQlAssigneeConnection {
    nodes: Vec<Option<GraphQlActor>>,
}

#[derive(Deserialize)]
struct GraphQlLabelConnection {
    nodes: Vec<Option<GraphQlLabelNode>>,
}

#[derive(Deserialize)]
struct GraphQlLabelNode {
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphQlTotalCount {
    total_count: u32,
}

#[derive(Deserialize)]
struct RepoPrSearchGraphQlData {
    search: RepoPrSearchConnection,
}

#[derive(Deserialize)]
struct RepoPrSearchConnection {
    nodes: Vec<Option<RepoPrSearchNode>>,
}

#[derive(Deserialize)]
#[serde(tag = "__typename")]
enum RepoPrSearchNode {
    PullRequest(Box<GraphQlSearchPrNode>),
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphQlSearchPrNode {
    number: u64,
    title: String,
    url: String,
    state: String,
    is_draft: bool,
    created_at: String,
    updated_at: String,
    merged_at: Option<String>,
    body: String,
    author: Option<GraphQlTypedActor>,
}

#[derive(Deserialize)]
struct GraphQlTypedActor {
    #[serde(rename = "__typename")]
    actor_type: Option<String>,
    login: String,
}

#[derive(Deserialize)]
struct RestIssueItem {
    number: u64,
    title: String,
    html_url: String,
    state: String,
    user: Option<RestUser>,
    #[serde(default)]
    assignees: Vec<RestUser>,
    #[serde(default)]
    labels: Vec<RestLabel>,
    body: Option<String>,
    created_at: String,
    updated_at: String,
    #[serde(default)]
    comments: u32,
    pull_request: Option<Value>,
}

#[derive(Deserialize)]
struct RestPullItem {
    number: u64,
    title: String,
    html_url: String,
    state: String,
    user: Option<RestUser>,
    #[serde(default)]
    draft: bool,
    created_at: String,
    updated_at: String,
    merged_at: Option<String>,
    body: Option<String>,
}

#[derive(Deserialize)]
struct RestCommentItem {
    user: Option<RestUser>,
    author_association: Option<String>,
    created_at: String,
    body: Option<String>,
    html_url: String,
}

#[derive(Deserialize)]
struct RestRepoResponse {
    full_name: String,
    html_url: String,
    description: Option<String>,
    stargazers_count: u64,
    language: Option<String>,
    license: Option<RestLicense>,
    #[serde(default)]
    archived: bool,
    #[serde(default)]
    disabled: bool,
    pushed_at: Option<String>,
    pull_request_creation_policy: Option<String>,
}

#[derive(Deserialize)]
struct RestLicense {
    spdx_id: Option<String>,
}

#[derive(Deserialize)]
struct RestUser {
    login: String,
    #[serde(rename = "type")]
    user_type: Option<String>,
}

#[derive(Deserialize)]
struct RestLabel {
    name: String,
}

#[derive(Deserialize)]
struct GraphQlResponse<T> {
    data: Option<T>,
    errors: Option<Vec<GraphQlErrorItem>>,
}

#[derive(Deserialize)]
struct GraphQlErrorItem {
    message: String,
    #[serde(rename = "type")]
    error_type: Option<String>,
}

#[derive(Deserialize)]
struct RepoFilesGraphQlData {
    repository: Option<RepoFilesGraphQlRepo>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RepoFilesGraphQlRepo {
    contributing_root: Option<GraphQlBlobObject>,
    contributing_lower: Option<GraphQlBlobObject>,
    contributing_github: Option<GraphQlBlobObject>,
    pr_template_github_lower: Option<GraphQlBlobObject>,
    pr_template_github_upper: Option<GraphQlBlobObject>,
    pr_template_root_upper: Option<GraphQlBlobObject>,
    #[serde(default)]
    agents_root: Option<GraphQlBlobObject>,
    #[serde(default)]
    agents_lower: Option<GraphQlBlobObject>,
    #[serde(default)]
    agents_github: Option<GraphQlBlobObject>,
    #[serde(default)]
    claude_root: Option<GraphQlBlobObject>,
    #[serde(default)]
    claude_github: Option<GraphQlBlobObject>,
    #[serde(default)]
    ai_policy_root: Option<GraphQlBlobObject>,
    #[serde(default)]
    ai_policy_github: Option<GraphQlBlobObject>,
    #[serde(default)]
    contributing_ai_root: Option<GraphQlBlobObject>,
    #[serde(default)]
    contributing_ai_github: Option<GraphQlBlobObject>,
    issue_templates_dir: Option<GraphQlTreeObject>,
}

#[derive(Deserialize)]
struct GraphQlBlobObject {
    text: Option<String>,
}

#[derive(Deserialize)]
struct GraphQlTreeObject {
    entries: Option<Vec<GraphQlTreeEntry>>,
}

#[derive(Deserialize)]
struct GraphQlTreeEntry {
    name: String,
    object: Option<GraphQlBlobObject>,
}

#[derive(Deserialize)]
struct LinkedPrsGraphQlData {
    repository: Option<LinkedPrsGraphQlRepo>,
}

#[derive(Deserialize)]
struct LinkedPrsGraphQlRepo {
    issue: Option<LinkedPrsGraphQlIssue>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LinkedPrsGraphQlIssue {
    timeline_items: Option<TimelineConnection>,
}

#[derive(Deserialize)]
struct TimelineConnection {
    nodes: Vec<Option<TimelineItemNode>>,
}

#[derive(Deserialize)]
#[serde(tag = "__typename")]
enum TimelineItemNode {
    CrossReferencedEvent {
        source: Option<TimelinePrSource>,
    },
    ConnectedEvent {
        subject: Option<TimelinePrSource>,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(tag = "__typename")]
enum TimelinePrSource {
    PullRequest(GraphQlLinkedPr),
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct GraphQlLinkedPr {
    number: u64,
    title: String,
    state: String,
    url: String,
    author: Option<GraphQlActor>,
}

#[derive(Deserialize)]
struct GraphQlActor {
    login: String,
}

#[derive(Deserialize)]
struct AuthorOpenPrsGraphQlData {
    search: OpenPrSearchConnection,
}

#[derive(Deserialize)]
struct OpenPrSearchConnection {
    nodes: Vec<Option<OpenPrSearchNode>>,
}

#[derive(Deserialize)]
#[serde(tag = "__typename")]
enum OpenPrSearchNode {
    PullRequest(Box<GraphQlOpenPrNode>),
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphQlOpenPrNode {
    repository: GraphQlRepoName,
    number: u64,
    title: String,
    url: String,
    is_draft: bool,
    created_at: String,
    updated_at: String,
    mergeable: Option<String>,
    merge_state_status: Option<String>,
    review_decision: Option<String>,
    review_threads: Option<GraphQlThreadConnection>,
    latest_reviews: Option<GraphQlReviewConnection>,
    commits: GraphQlCommitConnection,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphQlRepoName {
    name_with_owner: String,
}

#[derive(Deserialize)]
struct GraphQlThreadConnection {
    nodes: Vec<Option<GraphQlReviewThread>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphQlReviewThread {
    is_resolved: bool,
}

#[derive(Deserialize)]
struct GraphQlReviewConnection {
    nodes: Vec<Option<GraphQlReviewNode>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphQlReviewNode {
    author: Option<GraphQlActor>,
    state: String,
    submitted_at: Option<String>,
    commit: Option<GraphQlOid>,
}

#[derive(Deserialize)]
struct GraphQlOid {
    oid: String,
}

#[derive(Deserialize)]
struct GraphQlCommitConnection {
    nodes: Vec<Option<GraphQlCommitNode>>,
}

#[derive(Deserialize)]
struct GraphQlCommitNode {
    commit: GraphQlCommitDetail,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphQlCommitDetail {
    oid: String,
    status_check_rollup: Option<GraphQlStatusRollup>,
    check_suites: Option<GraphQlCheckSuitesConnection>,
}

#[derive(Deserialize)]
struct GraphQlStatusRollup {
    contexts: GraphQlStatusContextConnection,
}

#[derive(Deserialize)]
struct GraphQlStatusContextConnection {
    nodes: Vec<Option<StatusContextNode>>,
}

#[derive(Deserialize)]
#[serde(tag = "__typename")]
enum StatusContextNode {
    #[serde(rename_all = "camelCase")]
    CheckRun {
        name: String,
        status: String,
        conclusion: Option<String>,
        details_url: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    StatusContext {
        context: String,
        state: String,
        target_url: Option<String>,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct GraphQlCheckSuitesConnection {
    nodes: Vec<Option<GraphQlCheckSuite>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphQlCheckSuite {
    app: Option<GraphQlAppName>,
    workflow_run: Option<GraphQlWorkflowRun>,
    check_runs: Option<GraphQlSuiteCheckRuns>,
}

#[derive(Deserialize)]
struct GraphQlAppName {
    name: String,
}

#[derive(Deserialize)]
struct GraphQlWorkflowRun {
    url: Option<String>,
    workflow: Option<GraphQlWorkflowName>,
}

#[derive(Deserialize)]
struct GraphQlWorkflowName {
    name: String,
}

#[derive(Deserialize)]
struct GraphQlSuiteCheckRuns {
    nodes: Vec<Option<GraphQlSuiteCheckRun>>,
}

#[derive(Deserialize)]
struct GraphQlSuiteCheckRun {
    #[allow(dead_code)]
    name: String,
    status: String,
    conclusion: Option<String>,
}

#[derive(Deserialize)]
struct AuthorMergedPrsGraphQlData {
    search: MergedPrSearchConnection,
}

#[derive(Deserialize)]
struct MergedPrSearchConnection {
    nodes: Vec<Option<MergedPrSearchNode>>,
}

#[derive(Deserialize)]
#[serde(tag = "__typename")]
enum MergedPrSearchNode {
    PullRequest(Box<GraphQlMergedPrNode>),
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphQlMergedPrNode {
    repository: GraphQlMergedRepoMeta,
    number: u64,
    title: String,
    url: String,
    body: String,
    created_at: String,
    merged_at: Option<String>,
    merged_by: Option<GraphQlActor>,
    merge_commit: Option<GraphQlOid>,
    closing_issues_references: Option<GraphQlIssueRefConnection>,
    additions: u64,
    deletions: u64,
    changed_files: u64,
    files: Option<GraphQlFileConnection>,
    reviews: Option<GraphQlApprovedReviewConnection>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphQlMergedRepoMeta {
    name_with_owner: String,
    url: String,
    description: Option<String>,
    primary_language: Option<GraphQlLanguageName>,
    license_info: Option<GraphQlLicenseSpdx>,
}

#[derive(Deserialize)]
struct GraphQlLanguageName {
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphQlLicenseSpdx {
    spdx_id: Option<String>,
}

#[derive(Deserialize)]
struct GraphQlIssueRefConnection {
    nodes: Vec<Option<GraphQlIssueRefNode>>,
}

#[derive(Deserialize)]
struct GraphQlIssueRefNode {
    number: u64,
    title: String,
    url: String,
}

#[derive(Deserialize)]
struct GraphQlFileConnection {
    nodes: Vec<Option<GraphQlFileNode>>,
}

#[derive(Deserialize)]
struct GraphQlFileNode {
    path: String,
}

#[derive(Deserialize)]
struct GraphQlApprovedReviewConnection {
    nodes: Vec<Option<GraphQlApprovedReview>>,
}

#[derive(Deserialize)]
struct GraphQlApprovedReview {
    author: Option<GraphQlActor>,
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Arc;
    use std::time::Duration;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::sync::Mutex;

    use super::*;

    struct TestResponse {
        status: u16,
        headers: Vec<(&'static str, &'static str)>,
        body: String,
    }

    async fn spawn_stub_server(
        responses: Vec<TestResponse>,
    ) -> (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let queue = Arc::new(Mutex::new(VecDeque::from(responses)));
        let captured_requests = Arc::new(Mutex::new(Vec::new()));
        let captured_clone = Arc::clone(&captured_requests);

        let handle = tokio::spawn(async move {
            loop {
                let next_resp = {
                    let mut guard = queue.lock().await;
                    guard.pop_front()
                };
                let Some(resp) = next_resp else {
                    break;
                };

                let (mut stream, _) = listener.accept().await.expect("accept");
                let mut buf = vec![0_u8; 8192];
                let n = stream.read(&mut buf).await.expect("read");
                let raw_req = String::from_utf8_lossy(&buf[..n]).to_string();
                captured_clone.lock().await.push(raw_req);

                let reason = match resp.status {
                    200 => "OK",
                    401 => "Unauthorized",
                    404 => "Not Found",
                    429 => "Too Many Requests",
                    503 => "Service Unavailable",
                    _ => "Error",
                };

                let mut raw_reply = format!(
                    "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
                    resp.status,
                    reason,
                    resp.body.len()
                );
                for (k, v) in resp.headers {
                    raw_reply.push_str(&format!("{k}: {v}\r\n"));
                }
                raw_reply.push_str("\r\n");
                raw_reply.push_str(&resp.body);

                stream.write_all(raw_reply.as_bytes()).await.expect("write");
                stream.shutdown().await.expect("shutdown");
            }
        });

        (format!("http://{addr}"), captured_requests, handle)
    }

    #[tokio::test]
    async fn sends_bearer_auth_and_records_rate_limit_headers() {
        let body = serde_json::json!({
            "full_name": "acme/widget",
            "html_url": "https://github.com/acme/widget",
            "description": "Fast widget",
            "stargazers_count": 420,
            "language": "Rust",
            "license": { "spdx_id": "MIT" },
            "archived": false,
            "disabled": false,
            "pushed_at": "2026-12-01T10:00:00Z",
            "pull_request_creation_policy": "all"
        })
        .to_string();

        let (base_url, requests, handle) = spawn_stub_server(vec![TestResponse {
            status: 200,
            headers: vec![
                ("x-ratelimit-limit", "5000"),
                ("x-ratelimit-remaining", "4991"),
                ("x-ratelimit-reset", "1764700000"),
                ("x-ratelimit-resource", "core"),
            ],
            body,
        }])
        .await;

        let client = ReqwestGitHubClient::with_options(
            "test-token-not-real",
            base_url,
            RetryPolicy::default(),
        )
        .expect("client");

        let info = client.get_repo_info("acme", "widget").await.expect("repo");
        assert_eq!(info.full_name, "acme/widget");
        assert_eq!(info.license_spdx.as_deref(), Some("MIT"));
        assert_eq!(info.pull_request_creation_policy.as_deref(), Some("all"));

        let rate = client.last_rate_limit().expect("rate limit");
        assert_eq!(rate.limit, 5000);
        assert_eq!(rate.remaining, 4991);
        assert_eq!(rate.resource.as_deref(), Some("core"));

        let debug_str = format!("{client:?}");
        assert!(!debug_str.contains("test-token-not-real"));
        assert!(debug_str.contains("[REDACTED]"));

        let captured = requests.lock().await;
        let first_req = captured[0].to_ascii_lowercase();
        assert!(first_req.contains("authorization: bearer test-token-not-real"));
        assert!(first_req.contains("user-agent: openfire-core/0.1.0"));
        drop(captured);
        handle.await.expect("server");
    }

    #[tokio::test]
    async fn retries_429_and_503_then_succeeds() {
        let ok_body = serde_json::json!({
            "full_name": "acme/retry-repo",
            "html_url": "https://github.com/acme/retry-repo",
            "description": null,
            "stargazers_count": 10,
            "language": "TypeScript",
            "license": null,
            "archived": false,
            "disabled": false,
            "pushed_at": null,
            "pull_request_creation_policy": "collaborators_only"
        })
        .to_string();

        let (base_url, requests, handle) = spawn_stub_server(vec![
            TestResponse {
                status: 429,
                headers: vec![("retry-after", "0")],
                body: r#"{"message":"secondary rate limit"}"#.to_string(),
            },
            TestResponse {
                status: 503,
                headers: vec![],
                body: r#"{"message":"service unavailable"}"#.to_string(),
            },
            TestResponse {
                status: 200,
                headers: vec![
                    ("x-ratelimit-limit", "5000"),
                    ("x-ratelimit-remaining", "4990"),
                ],
                body: ok_body,
            },
        ])
        .await;

        let policy = RetryPolicy {
            max_retries: 2,
            base_delay: Duration::from_millis(1),
            max_delay: Duration::from_millis(5),
        };
        let client =
            ReqwestGitHubClient::with_options("stub-token", base_url, policy).expect("client");

        let info = client
            .get_repo_info("acme", "retry-repo")
            .await
            .expect("retry succeeds");
        assert_eq!(
            info.pull_request_creation_policy.as_deref(),
            Some("collaborators_only")
        );
        assert_eq!(requests.lock().await.len(), 3);
        handle.await.expect("server");
    }

    #[tokio::test]
    async fn maps_401_and_404_without_retrying() {
        let (base_url, requests, handle) = spawn_stub_server(vec![
            TestResponse {
                status: 401,
                headers: vec![],
                body: r#"{"message":"Bad credentials"}"#.to_string(),
            },
            TestResponse {
                status: 404,
                headers: vec![],
                body: r#"{"message":"Not Found"}"#.to_string(),
            },
        ])
        .await;

        let policy = RetryPolicy {
            max_retries: 2,
            base_delay: Duration::from_millis(1),
            max_delay: Duration::from_millis(5),
        };
        let client =
            ReqwestGitHubClient::with_options("stub-token", base_url, policy).expect("client");

        let err_401 = client
            .get_repo_info("acme", "missing")
            .await
            .expect_err("401");
        assert!(matches!(err_401, GitHubClientError::Unauthorized));

        let err_404 = client
            .get_repo_info("acme", "missing")
            .await
            .expect_err("404");
        assert!(matches!(err_404, GitHubClientError::NotFound { .. }));
        assert_eq!(requests.lock().await.len(), 2);
        handle.await.expect("server");
    }

    #[tokio::test]
    async fn parses_graphql_repo_files_linked_prs_and_author_open_prs() {
        let files_body = serde_json::json!({
            "data": {
                "repository": {
                    "contributingRoot": { "text": "Only open PRs with approved label." },
                    "contributingLower": null,
                    "contributingGithub": null,
                    "prTemplateGithubLower": null,
                    "prTemplateGithubUpper": { "text": "## Checklist" },
                    "prTemplateRootUpper": null,
                    "agentsRoot": { "text": "Do not open pull requests against this repository." },
                    "issueTemplatesDir": {
                        "entries": [
                            { "name": "bug.yml", "object": { "text": "name: Bug" } }
                        ]
                    }
                }
            }
        })
        .to_string();

        let linked_body = serde_json::json!({
            "data": {
                "repository": {
                    "issue": {
                        "timelineItems": {
                            "nodes": [
                                {
                                    "__typename": "CrossReferencedEvent",
                                    "source": {
                                        "__typename": "PullRequest",
                                        "number": 205,
                                        "title": "fix: trailing slash",
                                        "state": "OPEN",
                                        "url": "https://github.com/acme/open-ready/pull/205",
                                        "author": { "login": "contributor-x" }
                                    }
                                }
                            ]
                        }
                    }
                }
            }
        })
        .to_string();

        let open_prs_body = serde_json::json!({
            "data": {
                "search": {
                    "nodes": [
                        {
                            "__typename": "PullRequest",
                            "repository": { "nameWithOwner": "strictorg/approved-gatekeeper" },
                            "number": 802,
                            "title": "fix: csv backslash",
                            "url": "https://github.com/strictorg/approved-gatekeeper/pull/802",
                            "isDraft": false,
                            "createdAt": "2026-11-30T12:00:00Z",
                            "updatedAt": "2026-12-01T16:30:00Z",
                            "mergeable": "MERGEABLE",
                            "mergeStateStatus": "BLOCKED",
                            "reviewDecision": "REVIEW_REQUIRED",
                            "reviewThreads": { "nodes": [{ "isResolved": false }] },
                            "latestReviews": { "nodes": [] },
                            "commits": {
                                "nodes": [{
                                    "commit": {
                                        "oid": "sha-802",
                                        "statusCheckRollup": {
                                            "contexts": {
                                                "nodes": [{
                                                    "__typename": "CheckRun",
                                                    "name": "build",
                                                    "status": "COMPLETED",
                                                    "conclusion": "SUCCESS",
                                                    "detailsUrl": "https://github.com/runs/1"
                                                }]
                                            }
                                        },
                                        "checkSuites": {
                                            "nodes": [{
                                                "app": { "name": "GitHub Actions" },
                                                "workflowRun": {
                                                    "url": "https://github.com/actions/runs/9",
                                                    "workflow": { "name": "CI Gate" }
                                                },
                                                "checkRuns": {
                                                    "nodes": [{
                                                        "name": "CI Gate",
                                                        "status": "COMPLETED",
                                                        "conclusion": "ACTION_REQUIRED"
                                                    }]
                                                }
                                            }]
                                        }
                                    }
                                }]
                            }
                        }
                    ]
                }
            }
        })
        .to_string();

        let (base_url, _requests, handle) = spawn_stub_server(vec![
            TestResponse {
                status: 200,
                headers: vec![],
                body: files_body,
            },
            TestResponse {
                status: 200,
                headers: vec![],
                body: linked_body,
            },
            TestResponse {
                status: 200,
                headers: vec![],
                body: open_prs_body,
            },
        ])
        .await;

        let client =
            ReqwestGitHubClient::with_options("stub-token", base_url, RetryPolicy::default())
                .expect("client");

        let repo_files = client
            .get_repo_files("strictorg", "approved-gatekeeper")
            .await
            .expect("files");
        assert!(
            repo_files
                .contributing_md
                .as_deref()
                .is_some_and(|s| s.contains("approved label"))
        );
        assert_eq!(repo_files.pr_template.as_deref(), Some("## Checklist"));
        assert_eq!(repo_files.issue_templates.len(), 1);
        assert_eq!(repo_files.agent_docs.len(), 1);
        assert_eq!(repo_files.agent_docs[0].0, "AGENTS.md");

        let linked = client
            .list_linked_prs("acme", "open-ready", 104)
            .await
            .expect("linked");
        assert_eq!(linked.len(), 1);
        assert_eq!(linked[0].number, 205);
        assert_eq!(linked[0].state, PrState::Open);

        let open_prs = client
            .list_author_open_prs("test-contributor", 10)
            .await
            .expect("open prs");
        assert_eq!(open_prs.len(), 1);
        assert_eq!(open_prs[0].unresolved_threads, 1);
        assert_eq!(open_prs[0].actions_runs.len(), 1);
        assert_eq!(
            open_prs[0].actions_runs[0].conclusion.as_deref(),
            Some("ACTION_REQUIRED")
        );

        handle.await.expect("server");
    }

    #[tokio::test]
    async fn parses_graphql_issue_and_repo_pr_search_results() {
        let issues_body = serde_json::json!({
            "data": {
                "search": {
                    "nodes": [
                        {
                            "__typename": "Issue",
                            "repository": { "nameWithOwner": "apache/hop" },
                            "number": 9837,
                            "title": "[Bug]: hop-config.json lost",
                            "url": "https://github.com/apache/hop/issues/9837",
                            "state": "OPEN",
                            "author": { "login": "reporter" },
                            "assignees": { "nodes": [] },
                            "labels": { "nodes": [{ "name": "bug" }] },
                            "body": "Steps to reproduce...",
                            "createdAt": "2026-11-30T10:00:00Z",
                            "updatedAt": "2026-12-01T10:00:00Z",
                            "comments": { "totalCount": 2 }
                        }
                    ]
                }
            }
        })
        .to_string();

        let prs_body = serde_json::json!({
            "data": {
                "search": {
                    "nodes": [
                        {
                            "__typename": "PullRequest",
                            "number": 9900,
                            "title": "fix: atomic config rename (#9837)",
                            "url": "https://github.com/apache/hop/pull/9900",
                            "state": "OPEN",
                            "isDraft": false,
                            "createdAt": "2026-12-01T11:00:00Z",
                            "updatedAt": "2026-12-01T12:00:00Z",
                            "mergedAt": null,
                            "body": "Fixes #9837",
                            "author": { "__typename": "User", "login": "dev-1" }
                        }
                    ]
                }
            }
        })
        .to_string();

        let (base_url, _requests, handle) = spawn_stub_server(vec![
            TestResponse {
                status: 200,
                headers: vec![],
                body: issues_body,
            },
            TestResponse {
                status: 200,
                headers: vec![],
                body: prs_body,
            },
        ])
        .await;

        let client =
            ReqwestGitHubClient::with_options("stub-token", base_url, RetryPolicy::default())
                .expect("client");

        let issues = client
            .search_issues("repo:apache/hop is:issue is:open", 10)
            .await
            .expect("issues");
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].repo, "apache/hop");
        assert_eq!(issues[0].number, 9837);
        assert_eq!(issues[0].comments_count, 2);

        let prs = client
            .search_repo_prs("apache", "hop", "9837", PrQueryState::All, 10)
            .await
            .expect("prs");
        assert_eq!(prs.len(), 1);
        assert_eq!(prs[0].number, 9900);
        assert!(!prs[0].is_bot);
        assert_eq!(prs[0].state, PrState::Open);

        handle.await.expect("server");
    }
}
