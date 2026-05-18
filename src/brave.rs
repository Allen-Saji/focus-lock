//! Talks to Brave/Chromium via the DevTools Protocol HTTP JSON endpoint on
//! port 9222. Polling-based — simpler than a WebSocket event subscription and
//! latency of ~500ms is invisible for our use case.
//!
//! Endpoints used:
//!   GET /json                  -> list of targets
//!   GET /json/new?<url>        -> create a new tab, returns new target
//!   GET /json/close/<id>       -> close target by id

use anyhow::{anyhow, Context, Result};
use serde::Deserialize;
use std::time::Duration;

// Use 127.0.0.1 explicitly: "localhost" can resolve to ::1 first, and Chromium
// happens to bind on both 127.0.0.1 *and* ::1 — two parallel browsers could end
// up on the same "port" via different families. Pin to IPv4 to avoid ambiguity.
const CDP_BASE: &str = "http://127.0.0.1:9222";
const TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Deserialize)]
pub struct Target {
    pub id: String,
    pub url: String,
    pub title: String,
    #[serde(rename = "type")]
    pub kind: String,
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(TIMEOUT)
        .timeout_read(TIMEOUT)
        .timeout_write(TIMEOUT)
        .build()
}

pub fn is_reachable() -> bool {
    agent()
        .get(&format!("{CDP_BASE}/json/version"))
        .call()
        .is_ok()
}

/// All targets (any kind).
pub fn list_targets() -> Result<Vec<Target>> {
    let resp = agent()
        .get(&format!("{CDP_BASE}/json"))
        .call()
        .context("GET /json")?;
    let body = resp.into_string().context("read body")?;
    let targets: Vec<Target> = serde_json::from_str(&body).context("parse /json")?;
    Ok(targets)
}

/// Page-type targets only (i.e. actual tabs the user sees).
pub fn list_pages() -> Result<Vec<Target>> {
    Ok(list_targets()?
        .into_iter()
        .filter(|t| t.kind == "page")
        .filter(|t| !is_internal_url(&t.url))
        .collect())
}

/// Brave/Chromium internal URLs we should never touch.
fn is_internal_url(url: &str) -> bool {
    url.starts_with("devtools://")
        || url.starts_with("chrome-extension://")
        || url == "about:blank"
}

pub fn close_target(id: &str) -> Result<()> {
    // Brave 130+ requires PUT for write-effecting endpoints (was GET).
    let resp = agent()
        .put(&format!("{CDP_BASE}/json/close/{id}"))
        .call();
    match resp {
        Ok(_) => Ok(()),
        // 404 = already closed. 405 = older Brave still wants GET; fall through.
        Err(ureq::Error::Status(404, _)) => Ok(()),
        Err(ureq::Error::Status(405, _)) => agent()
            .get(&format!("{CDP_BASE}/json/close/{id}"))
            .call()
            .map(|_| ())
            .or_else(|e| match e {
                ureq::Error::Status(404, _) => Ok(()),
                _ => Err(anyhow!("close {id}: {e}")),
            }),
        Err(e) => Err(anyhow!("close {id}: {e}")),
    }
}

/// Open a URL in a new tab. Returns the new target's id.
pub fn open_url(url: &str) -> Result<String> {
    // Brave 130+ requires PUT (was GET). Fall back to GET if server says 405.
    let body = match agent()
        .put(&format!("{CDP_BASE}/json/new?{url}"))
        .call()
    {
        Ok(r) => r.into_string().context("read body")?,
        Err(ureq::Error::Status(405, _)) => agent()
            .get(&format!("{CDP_BASE}/json/new?{url}"))
            .call()
            .with_context(|| format!("open {url} (GET fallback)"))?
            .into_string()
            .context("read body")?,
        Err(e) => return Err(anyhow!("open {url}: {e}")),
    };
    let t: Target = serde_json::from_str(&body).context("parse /json/new")?;
    Ok(t.id)
}
