use std::sync::Arc;

use http_body_util::{BodyExt, Limited};
use openfire_core::{
    ConfigError, EnvOptions, GitHubClient, GitHubClientError, PreCheckResult, ReqwestGitHubClient,
    check_issue_eligibility, parse_issue_url, resolve_github_token,
};
use serde::Deserialize;
use serde_json::{Value, json};
use vercel_runtime::{Error, Request, Response, run, service_fn};

const MAX_REQUEST_BODY_BYTES: usize = 16 * 1024;

#[derive(Debug, Deserialize)]
struct CheckRequestPayload {
    url: String,
}

#[derive(Debug)]
struct ApiReply {
    status: u16,
    body: Value,
}

#[tokio::main]
async fn main() -> Result<(), Error> {
    run(service_fn(handler)).await
}

async fn handler(req: Request) -> Result<Response<Value>, Error> {
    let method = req.method().as_str().to_string();
    let query = req.uri().query().map(str::to_string);
    let env_opts = EnvOptions::from_process();

    let reply = match method.as_str() {
        "GET" => handle_get_request(query.as_deref(), &env_opts).await,
        "POST" => match read_limited_body(req).await {
            Ok(bytes) => handle_post_request(&bytes, &env_opts).await,
            Err(reply) => reply,
        },
        _ => ApiReply {
            status: 405,
            body: json!({
                "error": "Method not allowed. Use POST /api/check with {\"url\": \"...\"} or GET /api/check.",
                "code": "method_not_allowed"
            }),
        },
    };

    build_json_response(reply)
}

async fn read_limited_body(req: Request) -> Result<Vec<u8>, ApiReply> {
    let limited = Limited::new(req.into_body(), MAX_REQUEST_BODY_BYTES);
    match limited.collect().await {
        Ok(collected) => Ok(collected.to_bytes().to_vec()),
        Err(_) => Err(ApiReply {
            status: 413,
            body: json!({
                "error": "Request payload too large (max 16 KB).",
                "code": "payload_too_large"
            }),
        }),
    }
}

async fn handle_get_request(query: Option<&str>, env_opts: &EnvOptions) -> ApiReply {
    if let Some(target) = query.and_then(|q| extract_query_param(q, "url")) {
        let token = match resolve_github_token(env_opts) {
            Ok(tok) => tok,
            Err(ConfigError::MissingToken) => return missing_token_reply(),
            Err(err) => return config_error_reply(err),
        };
        let client: Arc<dyn GitHubClient> = match ReqwestGitHubClient::new(token) {
            Ok(c) => Arc::new(c),
            Err(err) => return github_error_reply(err),
        };
        return run_issue_check_with_client(&target, client.as_ref()).await;
    }

    let configured = resolve_github_token(env_opts).is_ok();
    ApiReply {
        status: 200,
        body: json!({
            "service": "openfire-api",
            "status": "ok",
            "configured": configured
        }),
    }
}

async fn handle_post_request(body_bytes: &[u8], env_opts: &EnvOptions) -> ApiReply {
    let payload: CheckRequestPayload = match serde_json::from_slice(body_bytes) {
        Ok(p) => p,
        Err(_) => {
            return ApiReply {
                status: 400,
                body: json!({
                    "error": "Invalid JSON body. Expected {\"url\": \"https://github.com/owner/repo/issues/123\"}.",
                    "code": "invalid_json"
                }),
            };
        }
    };

    let token = match resolve_github_token(env_opts) {
        Ok(tok) => tok,
        Err(ConfigError::MissingToken) => return missing_token_reply(),
        Err(err) => return config_error_reply(err),
    };

    let client: Arc<dyn GitHubClient> = match ReqwestGitHubClient::new(token) {
        Ok(c) => Arc::new(c),
        Err(err) => return github_error_reply(err),
    };

    run_issue_check_with_client(&payload.url, client.as_ref()).await
}

async fn run_issue_check_with_client(target: &str, client: &dyn GitHubClient) -> ApiReply {
    let (owner, repo, number) = match parse_issue_url(target) {
        Ok(parts) => parts,
        Err(err) => {
            return ApiReply {
                status: 400,
                body: json!({
                    "configured": true,
                    "error": err.to_string(),
                    "code": "invalid_issue_url"
                }),
            };
        }
    };

    match check_issue_eligibility(client, &owner, &repo, number).await {
        Ok((issue, pre_check)) => ApiReply {
            status: 200,
            body: json!({
                "configured": true,
                "issue": issue,
                "preCheck": pre_check_to_json(&pre_check),
            }),
        },
        Err(err) => github_error_reply(err),
    }
}

fn pre_check_to_json(result: &PreCheckResult) -> Value {
    serde_json::to_value(result).unwrap_or_else(|_| json!({}))
}

fn missing_token_reply() -> ApiReply {
    ApiReply {
        status: 503,
        body: json!({
            "configured": false,
            "code": "missing_github_token",
            "error": "Live inspection requires GITHUB_TOKEN configured in Vercel Environment Variables (or local .env.local). Run `openfire check <issue-url>` locally with your token configured."
        }),
    }
}

fn config_error_reply(err: ConfigError) -> ApiReply {
    ApiReply {
        status: 500,
        body: json!({
            "configured": false,
            "code": "config_error",
            "error": err.to_string()
        }),
    }
}

fn github_error_reply(err: GitHubClientError) -> ApiReply {
    let (status, code) = match &err {
        GitHubClientError::Unauthorized => (401, "github_unauthorized"),
        GitHubClientError::NotFound { .. } => (404, "github_not_found"),
        GitHubClientError::RateLimited { status: 429, .. } => (429, "github_rate_limited"),
        GitHubClientError::RateLimited { .. } => (403, "github_forbidden"),
        GitHubClientError::InvalidInput(_) => (400, "invalid_input"),
        GitHubClientError::ServerError { .. }
        | GitHubClientError::Http(_)
        | GitHubClientError::Serialization(_)
        | GitHubClientError::GraphQl(_) => (502, "github_upstream_error"),
    };

    ApiReply {
        status,
        body: json!({
            "configured": true,
            "code": code,
            "error": err.to_string()
        }),
    }
}

fn extract_query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        let Some((k, v)) = pair.split_once('=') else {
            continue;
        };
        if k == key && !v.trim().is_empty() {
            return Some(percent_decode(v));
        }
    }
    None
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(h), Some(l)) = (from_hex(bytes[i + 1]), from_hex(bytes[i + 2])) {
                    out.push((h << 4) | l);
                    i += 3;
                    continue;
                }
                out.push(bytes[i]);
                i += 1;
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

const fn from_hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn build_json_response(reply: ApiReply) -> Result<Response<Value>, Error> {
    let response = Response::builder()
        .status(reply.status)
        .header("content-type", "application/json")
        .header("cache-control", "no-store")
        .body(reply.body)?;
    Ok(response)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use openfire_core::MockGitHubClient;

    use super::*;

    #[tokio::test]
    async fn returns_503_with_guidance_when_github_token_is_missing() {
        let opts = EnvOptions::from_map(BTreeMap::new());
        let body = br#"{"url":"https://github.com/acme/open-ready/issues/101"}"#;

        let reply = handle_post_request(body, &opts).await;
        assert_eq!(reply.status, 503);
        assert_eq!(reply.body["configured"], false);
        assert_eq!(reply.body["code"], "missing_github_token");
        assert!(
            reply.body["error"]
                .as_str()
                .is_some_and(|s| s.contains("GITHUB_TOKEN"))
        );
    }

    #[tokio::test]
    async fn get_health_probe_reports_unconfigured_token_safely() {
        let opts = EnvOptions::from_map(BTreeMap::new());
        let reply = handle_get_request(None, &opts).await;
        assert_eq!(reply.status, 200);
        assert_eq!(reply.body["configured"], false);
    }

    #[tokio::test]
    async fn returns_400_on_malformed_json_or_pull_request_url() {
        let mut map = BTreeMap::new();
        map.insert("GITHUB_TOKEN".to_string(), "mock-token".to_string());
        let opts = EnvOptions::from_map(map);

        let bad_json = handle_post_request(b"not-json", &opts).await;
        assert_eq!(bad_json.status, 400);
        assert_eq!(bad_json.body["code"], "invalid_json");

        let mock = MockGitHubClient::with_canonical_fixtures();
        let pr_url =
            run_issue_check_with_client("https://github.com/acme/open-ready/pull/199", &mock).await;
        assert_eq!(pr_url.status, 400);
        assert_eq!(pr_url.body["code"], "invalid_issue_url");
    }

    #[tokio::test]
    async fn evaluates_issue_and_serializes_precheck_result_cleanly() {
        let mock = MockGitHubClient::with_canonical_fixtures();
        let reply =
            run_issue_check_with_client("https://github.com/acme/open-ready/issues/101", &mock)
                .await;

        assert_eq!(reply.status, 200);
        assert_eq!(reply.body["configured"], true);
        assert_eq!(reply.body["issue"]["number"], 101);
        assert_eq!(reply.body["preCheck"]["verdict"], "ready");
    }

    #[test]
    fn decodes_percent_encoded_query_url() {
        let decoded = extract_query_param(
            "url=https%3A%2F%2Fgithub.com%2Facme%2Fopen-ready%2Fissues%2F101",
            "url",
        )
        .expect("url");
        assert_eq!(decoded, "https://github.com/acme/open-ready/issues/101");
    }
}
