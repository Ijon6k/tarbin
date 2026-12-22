use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::process::Command;

pub const REPO_URL: &str = "https://github.com/Ijon6k/tarbin";
pub const RELEASES_URL: &str = "https://github.com/Ijon6k/tarbin/releases/latest";
const LATEST_API_URL: &str = "https://api.github.com/repos/Ijon6k/tarbin/releases/latest";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub has_update: bool,
    pub release_url: String,
}

#[derive(Debug, Deserialize)]
struct GithubReleaseResponse {
    tag_name: String,
    html_url: Option<String>,
}

fn parse_semver(version: &str) -> Option<(u64, u64, u64)> {
    let clean = version.trim().trim_start_matches(['v', 'V']);
    let core = clean.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

pub fn compare_semver(current: &str, latest: &str) -> Option<Ordering> {
    let cur = parse_semver(current)?;
    let lat = parse_semver(latest)?;
    Some(lat.cmp(&cur))
}

pub fn check_for_updates(current_version: &str) -> Result<UpdateInfo, String> {
    let output = Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            "8",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            "User-Agent: tarbin-updater",
            LATEST_API_URL,
        ])
        .output()
        .map_err(|e| format!("Failed to run curl to check updates: {}", e))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = stderr.trim();
        return Err(if msg.is_empty() {
            "Could not reach GitHub Releases API".to_string()
        } else {
            format!("Update check failed: {}", msg)
        });
    }

    let body = String::from_utf8_lossy(&output.stdout);
    let release: GithubReleaseResponse =
        serde_json::from_str(&body).map_err(|e| format!("Invalid GitHub API response: {}", e))?;

    let latest_clean = release.tag_name.trim().trim_start_matches(['v', 'V']).to_string();
    let current_clean = current_version.trim().trim_start_matches(['v', 'V']).to_string();
    let has_update = compare_semver(&current_clean, &latest_clean)
        .map(|ord| ord == Ordering::Greater)
        .unwrap_or(false);

    Ok(UpdateInfo {
        current_version: current_clean,
        latest_version: latest_clean,
        has_update,
        release_url: release
            .html_url
            .filter(|u| u.starts_with("https://"))
            .unwrap_or_else(|| RELEASES_URL.to_string()),
    })
}
