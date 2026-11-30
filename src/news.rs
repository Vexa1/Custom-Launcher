//! Release news parsing.
//!
//! The feed is the project's own public GitHub releases, read-only. Nothing here follows a URL
//! from a response into another request: links are validated against `https://github.com/` and
//! opened only when the user clicks one.

use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewsItem {
    pub title: String,
    pub tag: String,
    pub published: String,
    pub body: String,
    pub url: String,
}

const MAX_ITEMS: usize = 6;
const MAX_BODY: usize = 1_200;

fn safe_url(raw: &str) -> Option<String> {
    if raw.starts_with("https://github.com/") || raw.starts_with("https://www.github.com/") {
        if !raw.chars().any(char::is_control) && raw.len() <= 512 {
            return Some(raw.to_string());
        }
    }
    None
}

fn short_date(raw: &str) -> String {
    raw.get(0..10).unwrap_or(raw).to_string()
}

/// Parse the GitHub releases array. Drafts are skipped, prereleases are kept, and a release
/// without a safe project link is dropped rather than shown as an unclickable/broken row.
pub fn parse_releases(value: &Value) -> Vec<NewsItem> {
    let Some(releases) = value.as_array() else {
        return Vec::new();
    };
    releases
        .iter()
        .filter(|release| !release.get("draft").and_then(Value::as_bool).unwrap_or(false))
        .filter_map(|release| {
            let tag = release.get("tag_name").and_then(Value::as_str)?.trim();
            if tag.is_empty() {
                return None;
            }
            let url = safe_url(release.get("html_url").and_then(Value::as_str)?)?;
            let title = release
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .unwrap_or(tag);
            let mut body = release
                .get("body")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if body.chars().count() > MAX_BODY {
                body = body.chars().take(MAX_BODY).collect::<String>() + "…";
            }
            Some(NewsItem {
                title: title.to_string(),
                tag: tag.to_string(),
                published: short_date(
                    release
                        .get("published_at")
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                ),
                body,
                url,
            })
        })
        .take(MAX_ITEMS)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_safe_releases_and_skips_drafts_and_foreign_links() {
        let json = serde_json::json!([
            {
                "tag_name": "v1.2.3",
                "name": "Stable",
                "body": "Fixes",
                "published_at": "2026-11-30T10:00:00Z",
                "html_url": "https://github.com/Vexa1/Custom-Launcher/releases/tag/v1.2.3",
                "draft": false
            },
            {
                "tag_name": "draft",
                "html_url": "https://github.com/Vexa1/Custom-Launcher/releases/tag/draft",
                "draft": true
            },
            {
                "tag_name": "evil",
                "html_url": "https://example.com/phish",
                "draft": false
            }
        ]);
        let items = parse_releases(&json);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].published, "2026-11-30");
        assert_eq!(items[0].title, "Stable");
    }
}
