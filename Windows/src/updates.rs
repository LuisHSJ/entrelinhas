//! New-version notice. Asks GitHub for the latest published release (once after launch, then
//! once a day) and tells the interface when it is newer than this build. Nothing is downloaded
//! or installed: the notice opens the release page in the browser.

use std::time::Duration;

use anyhow::{Result, bail};
use serde_json::Value;

const REPO_PAGE: &str = "https://github.com/LuisHSJ/entrelinhas";
const LATEST_API: &str = "https://api.github.com/repos/LuisHSJ/entrelinhas/releases/latest";

/// How long after launch the first check runs, and how often after that.
pub const FIRST_CHECK_AFTER: Duration = Duration::from_secs(30);
pub const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// Without the "v": "2.1.5".
    pub version: String,
    pub url: String,
}

/// What the last check found.
#[derive(Debug, Clone, Default)]
pub struct UpdateState {
    /// A release newer than this build.
    pub newer: Option<Release>,
    /// RFC 3339 time of the last check that got an answer.
    pub checked_at: Option<String>,
    pub checking: bool,
    /// Why the last check gave no answer, in words fit to show.
    pub error: Option<String>,
}

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// "v2.1.5", "2.1.5" or "2.1.5-beta.1" as [2, 1, 5]. None when it doesn't start with a number.
pub fn parse_version(raw: &str) -> Option<Vec<u64>> {
    let s = raw.trim().trim_start_matches(['v', 'V']);
    let core: &str = s.split(['-', '+', ' ']).next().unwrap_or("");
    let parts: Option<Vec<u64>> = core.split('.').map(|p| p.parse::<u64>().ok()).collect();
    parts.filter(|p| !p.is_empty())
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (Some(mut a), Some(mut b)) => {
            let n = a.len().max(b.len());
            a.resize(n, 0);
            b.resize(n, 0);
            a > b
        }
        _ => false,
    }
}

/// The release in GitHub's reply. Drafts and pre-releases don't count, and the page to open is
/// only ever one of this project's.
pub fn parse_release(json: &Value) -> Option<Release> {
    if json.get("draft").and_then(Value::as_bool) == Some(true)
        || json.get("prerelease").and_then(Value::as_bool) == Some(true)
    {
        return None;
    }
    let tag = json.get("tag_name").and_then(Value::as_str)?;
    let parts = parse_version(tag)?;
    let version = parts.iter().map(u64::to_string).collect::<Vec<_>>().join(".");
    let url = json
        .get("html_url")
        .and_then(Value::as_str)
        .filter(|u| u.starts_with(&format!("{REPO_PAGE}/")))
        .map(str::to_string)
        .unwrap_or_else(|| format!("{REPO_PAGE}/releases"));
    Some(Release { version, url })
}

/// The latest published release, or None when the project has published none.
pub async fn fetch_latest() -> Result<Option<Release>> {
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(15))
        .build()?;
    let res = client
        .get(LATEST_API)
        .header("User-Agent", format!("Entrelinhas/{}", current_version()))
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|_| anyhow::anyhow!("Sem conexão para procurar versões novas."))?;
    match res.status().as_u16() {
        200 => {}
        // No release published (or the page isn't public): nothing newer to offer.
        404 => return Ok(None),
        403 | 429 => bail!("O GitHub pediu para tentar mais tarde."),
        code => bail!("O GitHub respondeu {code} ao procurar versões novas."),
    }
    let json: Value = res.json().await.map_err(|_| anyhow::anyhow!("Resposta do GitHub ilegível."))?;
    Ok(parse_release(&json))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn compares_versions_by_number() {
        assert!(is_newer("v2.1.5", "2.1.4"));
        assert!(is_newer("2.10.0", "2.9.9"));
        assert!(is_newer("3", "2.9.9"));
        assert!(!is_newer("2.1.4", "2.1.4"));
        assert!(!is_newer("v2.1", "2.1.0"));
        assert!(!is_newer("2.1.3", "2.1.4"));
        assert!(!is_newer("latest", "2.1.4"));
        assert_eq!(parse_version("v2.1.5-beta.1"), Some(vec![2, 1, 5]));
    }

    #[test]
    fn reads_a_release_and_keeps_the_link_in_the_project() {
        let r = parse_release(&json!({
            "tag_name": "v2.2.0",
            "html_url": "https://github.com/LuisHSJ/entrelinhas/releases/tag/v2.2.0",
        }))
        .unwrap();
        assert_eq!(r.version, "2.2.0");
        assert!(r.url.ends_with("/tag/v2.2.0"));

        let elsewhere = parse_release(&json!({ "tag_name": "2.2.0", "html_url": "https://example.com/x" })).unwrap();
        assert_eq!(elsewhere.url, "https://github.com/LuisHSJ/entrelinhas/releases");

        assert!(parse_release(&json!({ "tag_name": "v2.2.0", "prerelease": true })).is_none());
        assert!(parse_release(&json!({ "tag_name": "v2.2.0", "draft": true })).is_none());
        assert!(parse_release(&json!({ "tag_name": "nightly" })).is_none());
    }
}
