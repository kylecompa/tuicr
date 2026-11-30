//! GraphQL read of a pull request's rendered HTML (`bodyHTML`) for the PR
//! overview's images.
//!
//! GitHub serves private attachments (`github.com/user-attachments/assets/…`)
//! only to a signed-in browser. In `bodyHTML` the same images point at
//! `private-user-images.githubusercontent.com` with a `jwt` that grants access
//! for about five minutes, and external images point at GitHub's camo proxy.
//! Those URLs download without credentials, so tuicr never sends a token to an
//! image host.

use serde::Deserialize;

use crate::error::{Result, TuicrError};
use crate::forge::traits::PullRequestImageUrls;
use crate::html_tags::img_srcs;

/// Conversation comments past this many keep their placeholders.
const MAX_COMMENTS: usize = 100;

pub(crate) fn build_query() -> String {
    format!(
        "query($owner: String!, $name: String!, $number: Int!) {{ \
         repository(owner: $owner, name: $name) {{ pullRequest(number: $number) {{ \
         bodyHTML comments(first: {MAX_COMMENTS}) {{ nodes {{ bodyHTML }} }} }} }} }}"
    )
}

#[derive(Debug, Deserialize)]
struct GhHtmlNode {
    #[serde(default, rename = "bodyHTML")]
    body_html: String,
}

#[derive(Debug, Deserialize)]
struct GhComments {
    #[serde(default)]
    nodes: Vec<GhHtmlNode>,
}

#[derive(Debug, Deserialize)]
struct GhPullRequest {
    #[serde(default, rename = "bodyHTML")]
    body_html: String,
    #[serde(default)]
    comments: Option<GhComments>,
}

#[derive(Debug, Deserialize)]
struct GhRepository {
    #[serde(default, rename = "pullRequest")]
    pull_request: Option<GhPullRequest>,
}

#[derive(Debug, Deserialize)]
struct GhData {
    #[serde(default)]
    repository: Option<GhRepository>,
}

#[derive(Debug, Deserialize)]
struct GhResponse {
    #[serde(default)]
    data: Option<GhData>,
}

pub(crate) fn parse_image_urls(output: &str) -> Result<PullRequestImageUrls> {
    let response: GhResponse = serde_json::from_str(output)
        .map_err(|e| TuicrError::Forge(format!("Failed to parse PR bodyHTML response: {e}")))?;
    let pr = response
        .data
        .and_then(|d| d.repository)
        .and_then(|r| r.pull_request)
        .ok_or_else(|| TuicrError::Forge("PR bodyHTML response has no pullRequest".into()))?;
    Ok(PullRequestImageUrls {
        description: img_srcs(&pr.body_html),
        comments: pr
            .comments
            .map(|c| c.nodes)
            .unwrap_or_default()
            .iter()
            .map(|node| img_srcs(&node.body_html))
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_read_signed_image_urls_per_body() {
        let output = r#"{"data":{"repository":{"pullRequest":{
            "bodyHTML":"<p><a href=\"https://private-user-images.githubusercontent.com/1/a.png?jwt=x\"><img src=\"https://private-user-images.githubusercontent.com/1/a.png?jwt=x\" alt=\"a\"></a></p>",
            "comments":{"nodes":[{"bodyHTML":"<p>no images</p>"},{"bodyHTML":"<img src=\"https://camo.githubusercontent.com/b\">"}]}
        }}}}"#;
        assert_eq!(
            parse_image_urls(output).unwrap(),
            PullRequestImageUrls {
                description: vec![
                    "https://private-user-images.githubusercontent.com/1/a.png?jwt=x".to_string()
                ],
                comments: vec![
                    vec![],
                    vec!["https://camo.githubusercontent.com/b".to_string()]
                ],
            }
        );
    }

    #[test]
    fn should_fail_without_a_pull_request() {
        assert!(parse_image_urls(r#"{"data":{"repository":null}}"#).is_err());
    }
}
