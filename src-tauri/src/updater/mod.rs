use crate::sha256::Sha256Hasher;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

pub const DEFAULT_REPO_SLUG: &str = "HrithikkShinde/Streamer-KIt-Plus";
const MIN_INSTALLER_BYTES: u64 = 1_000_000;
const MAX_INSTALLER_BYTES: u64 = 250 * 1024 * 1024;

pub fn repo_slug() -> &'static str {
    option_env!("STREAMER_KIT_REPO_SLUG")
        .map(str::trim)
        .filter(|s| {
            !s.is_empty()
                && s.matches('/').count() == 1
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.'))
        })
        .unwrap_or(DEFAULT_REPO_SLUG)
}

fn releases_api_url() -> String {
    format!(
        "https://api.github.com/repos/{}/releases?per_page=30",
        repo_slug()
    )
}

fn allowed_download_prefix() -> String {
    format!("https://github.com/{}/releases/download/", repo_slug())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppVersionInfo {
    pub current_version: String,
    pub current_build_tag: String,
    pub current_build_number: Option<u64>,
    pub repo_slug: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReleaseEntry {
    pub tag_name: String,
    pub name: String,
    pub published_at: String,
    pub notes: String,
    pub asset_name: String,
    pub asset_url: String,
    pub asset_size_bytes: u64,
    #[serde(default)]
    pub asset_sha256: Option<String>,
    pub build_number: Option<u64>,
    pub is_current: bool,
    pub is_newer: bool,
    pub is_older: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateCheckResult {
    pub current: AppVersionInfo,
    pub update_available: bool,
    pub latest: Option<ReleaseEntry>,
    pub releases: Vec<ReleaseEntry>,
    pub checked_at: String,
}

#[derive(Debug, Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
    size: u64,
    #[serde(default)]
    digest: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    name: Option<String>,
    body: Option<String>,
    draft: bool,
    published_at: Option<String>,
    assets: Vec<GitHubAsset>,
}

pub fn current_version_info() -> AppVersionInfo {
    let ver = option_env!("STREAMER_KIT_APP_VERSION")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(env!("CARGO_PKG_VERSION"))
        .to_string();
    let tag = option_env!("STREAMER_KIT_BUILD_TAG")
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("v{ver}-local"));
    let build_num = option_env!("STREAMER_KIT_BUILD_NUM")
        .and_then(|s| s.trim().parse::<u64>().ok())
        .or_else(|| parse_build_number(&tag));
    AppVersionInfo {
        current_version: ver,
        current_build_tag: tag,
        current_build_number: build_num,
        repo_slug: repo_slug().to_string(),
    }
}

pub fn parse_build_number(tag: &str) -> Option<u64> {
    let low = tag.trim().to_ascii_lowercase();
    if let Some(idx) = low.rfind("build.") {
        let digits: String = low[idx + 6..]
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if !digits.is_empty() {
            return digits.parse::<u64>().ok();
        }
    }
    if let Some(idx) = low.rfind("build-") {
        let digits: String = low[idx + 6..]
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if !digits.is_empty() {
            return digits.parse::<u64>().ok();
        }
    }
    None
}

pub fn parse_semver_tuple(tag: &str) -> Option<(u64, u64, u64)> {
    let raw = tag.trim();
    let without_os = raw
        .strip_prefix("linux-")
        .or_else(|| raw.strip_prefix("LINUX-"))
        .or_else(|| raw.strip_prefix("Linux-"))
        .unwrap_or(raw);
    let trimmed = without_os.trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

/// Returns `Some(Ordering)` comparing candidate release against current running app.
pub fn compare_release_to_current(
    candidate_tag: &str,
    candidate_build: Option<u64>,
    current: &AppVersionInfo,
) -> std::cmp::Ordering {
    if candidate_tag.eq_ignore_ascii_case(&current.current_build_tag) {
        return std::cmp::Ordering::Equal;
    }
    let cand_sv = parse_semver_tuple(candidate_tag);
    let cur_sv = parse_semver_tuple(&current.current_version);
    if let (Some(cs), Some(rs)) = (cand_sv, cur_sv) {
        if cs != rs {
            return cs.cmp(&rs);
        }
    }
    if let (Some(cb), Some(rb)) = (candidate_build, current.current_build_number) {
        return cb.cmp(&rb);
    }
    if candidate_build.is_some() && current.current_build_number.is_none() {
        // Local dev/unnumbered build vs CI numbered build: treat numbered release as newer unless tags match
        return std::cmp::Ordering::Greater;
    }
    std::cmp::Ordering::Less
}

pub fn is_linux_installer_filename(name: &str) -> bool {
    let n = name.trim();
    if n.len() < 12 || n.len() > 140 {
        return false;
    }
    if n.contains('/') || n.contains('\\') || n.contains("..") {
        return false;
    }
    if !n
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return false;
    }
    let low = n.to_ascii_lowercase();
    if !(low.starts_with("streamer-kit")
        || low.starts_with("streamerkit")
        || low.starts_with("streamer.kit")
        || low.starts_with("streamer_kit"))
    {
        return false;
    }
    low.ends_with(".appimage") || low.ends_with(".deb") || low.ends_with(".rpm")
}

pub fn is_valid_installer_filename(name: &str) -> bool {
    if is_linux_installer_filename(name) {
        return true;
    }
    let n = name.trim();
    if n.len() < 12 || n.len() > 120 {
        return false;
    }
    if n.contains('/') || n.contains('\\') || n.contains("..") {
        return false;
    }
    let low = n.to_ascii_lowercase();
    if !low.starts_with("streamerkit-setup-") || !low.ends_with(".exe") {
        return false;
    }
    n.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

pub fn pick_linux_asset_index_with_order(names: &[&str], exts: &[&str]) -> Option<usize> {
    for ext in exts {
        if let Some(idx) = names
            .iter()
            .position(|n| is_linux_installer_filename(n) && n.to_ascii_lowercase().ends_with(ext))
        {
            return Some(idx);
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn detect_linux_preferred_exts() -> [&'static str; 3] {
    if std::env::var_os("APPIMAGE").is_some() {
        return [".appimage", ".deb", ".rpm"];
    }
    if std::path::Path::new("/usr/bin/dpkg").exists() {
        return [".deb", ".appimage", ".rpm"];
    }
    if std::path::Path::new("/usr/bin/rpm").exists() {
        return [".rpm", ".appimage", ".deb"];
    }
    [".appimage", ".deb", ".rpm"]
}

pub fn pick_platform_asset_index(names: &[&str], is_linux: bool) -> Option<usize> {
    if is_linux {
        pick_linux_asset_index_with_order(names, &[".appimage", ".deb", ".rpm"])
    } else {
        names
            .iter()
            .position(|n| !is_linux_installer_filename(n) && is_valid_installer_filename(n))
    }
}

pub fn parse_trusted_release_download_url(url: &str) -> Option<(&str, &str)> {
    let u = url.trim();
    let prefix = allowed_download_prefix();
    let head = u.get(..prefix.len())?;
    if u.len() <= prefix.len() || !head.eq_ignore_ascii_case(&prefix) {
        return None;
    }
    if u.contains('@') || u.contains("..") || u.contains('?') || u.contains('#') {
        return None;
    }
    let rest = &u[prefix.len()..];
    let last_slash = rest.rfind('/')?;
    let tag_part = &rest[..last_slash];
    let file_part = &rest[last_slash + 1..];
    if tag_part.contains('/') || !is_valid_release_tag(tag_part) {
        return None;
    }
    if !is_valid_installer_filename(file_part) {
        return None;
    }
    Some((tag_part, file_part))
}

pub fn is_trusted_release_download_url(url: &str) -> bool {
    parse_trusted_release_download_url(url).is_some()
}

fn is_trusted_redirect_host(host: &str) -> bool {
    let h = host.to_ascii_lowercase();
    h == "github.com"
        || h == "api.github.com"
        || h == "objects.githubusercontent.com"
        || h == "release-assets.githubusercontent.com"
        || h == "github-releases.githubusercontent.com"
}

fn trusted_github_redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 5 {
            return attempt.error("Too many redirects while contacting GitHub");
        }
        let url = attempt.url();
        let is_https = url.scheme() == "https";
        let trusted = url
            .host_str()
            .map(is_trusted_redirect_host)
            .unwrap_or(false);
        if is_https && trusted {
            attempt.follow()
        } else {
            attempt.error("Blocked redirect to untrusted host")
        }
    })
}

/// Normalizes GitHub release titles (including legacy titles truncated by an unquoted YAML `#`)
/// into a concise desktop version label such as `v0.1.0 (Build 8)`.
pub fn format_release_display_name(
    raw_name: Option<&str>,
    tag_name: &str,
    build_number: Option<u64>,
) -> String {
    if let Some((maj, min, pat)) = parse_semver_tuple(tag_name) {
        return match build_number {
            Some(b) => format!("v{maj}.{min}.{pat} (Build {b})"),
            None => format!("v{maj}.{min}.{pat}"),
        };
    }
    let cleaned = raw_name.unwrap_or("").trim();
    if !cleaned.is_empty() && !cleaned.ends_with("(Build") && !cleaned.ends_with('(') {
        cleaned.to_string()
    } else {
        tag_name.trim().to_string()
    }
}

/// Parses a GitHub release asset digest (`"sha256:<64-hex>"` or raw 64-hex) into lowercase 64-char hex.
pub fn parse_sha256_digest(raw: Option<&str>) -> Option<String> {
    let s = raw?.trim();
    let hex_part = s
        .strip_prefix("sha256:")
        .or_else(|| s.strip_prefix("SHA256:"))
        .unwrap_or(s)
        .trim();
    if hex_part.len() == 64 && hex_part.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(hex_part.to_ascii_lowercase())
    } else {
        None
    }
}

fn is_valid_release_tag(tag: &str) -> bool {
    let t = tag.trim();
    !t.is_empty()
        && t.len() <= 80
        && !t.contains("..")
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

pub fn is_rolling_release_tag(tag: &str) -> bool {
    let t = tag.trim();
    t.eq_ignore_ascii_case("latest-build")
        || t.eq_ignore_ascii_case("linux-latest")
        || t.eq_ignore_ascii_case("windows-latest")
}

fn resolve_effective_expected_sha256(
    provided: Option<String>,
    published: Option<String>,
) -> Result<String, String> {
    let published = published.ok_or_else(|| {
        "Refused update: could not verify installer SHA-256 digest from official GitHub Release metadata."
            .to_string()
    })?;
    if let Some(p) = provided {
        if p != published {
            return Err(
                "Refused update: installer SHA-256 digest does not match official GitHub Release metadata."
                    .into(),
            );
        }
    }
    Ok(published)
}

async fn fetch_published_asset_sha256(
    client: &reqwest::Client,
    tag_name: &str,
    asset_name: &str,
) -> Option<String> {
    if !is_valid_release_tag(tag_name) {
        return None;
    }
    let url = format!(
        "https://api.github.com/repos/{}/releases/tags/{}",
        repo_slug(),
        tag_name.trim()
    );
    let resp = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let rel: GitHubRelease = resp.json().await.ok()?;
    rel.assets
        .into_iter()
        .find(|a| a.name == asset_name)
        .and_then(|a| parse_sha256_digest(a.digest.as_deref()))
}



fn resolve_update_staging_dir() -> PathBuf {
    #[cfg(target_os = "linux")]
    {
        if let Ok(xdg_cache) = std::env::var("XDG_CACHE_HOME") {
            let trimmed = xdg_cache.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed).join("streamer-kit").join("updates");
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            let trimmed = home.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed)
                    .join(".cache")
                    .join("streamer-kit")
                    .join("updates");
            }
        }
        std::env::temp_dir().join("StreamerKitUpdates")
    }
    #[cfg(not(target_os = "linux"))]
    {
        if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
            let trimmed = local_app_data.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed).join("StreamerKit").join("Updates");
            }
        }
        std::env::temp_dir().join("StreamerKitUpdates")
    }
}

fn prune_stale_installers(update_dir: &std::path::Path) {
    if let Ok(entries) = std::fs::read_dir(update_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                let low = name.to_ascii_lowercase();
                if low.starts_with("streamerkit-setup-")
                    && (low.ends_with(".exe") || low.ends_with(".exe.part"))
                {
                    let _ = std::fs::remove_file(&path);
                } else if (low.starts_with("streamer-kit")
                    || low.starts_with("streamerkit")
                    || low.starts_with("streamer.kit")
                    || low.starts_with("streamer_kit"))
                    && (low.ends_with(".appimage")
                        || low.ends_with(".deb")
                        || low.ends_with(".rpm")
                        || low.ends_with(".part"))
                {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
    }
}

struct CachedReleases {
    etag: Option<String>,
    result: UpdateCheckResult,
}

static RELEASES_CACHE: OnceLock<Mutex<Option<CachedReleases>>> = OnceLock::new();

fn releases_cache() -> &'static Mutex<Option<CachedReleases>> {
    RELEASES_CACHE.get_or_init(|| Mutex::new(None))
}

fn format_github_http_error(
    status_code: u16,
    status_display: &str,
    rate_remaining: Option<u64>,
    rate_reset_unix: Option<i64>,
    now_unix: i64,
) -> String {
    let is_rate_limited =
        status_code == 429 || (status_code == 403 && rate_remaining == Some(0));
    if is_rate_limited {
        if let Some(reset) = rate_reset_unix {
            let wait_secs = (reset - now_unix).max(0);
            let wait_mins = ((wait_secs + 59) / 60).max(1);
            return format!(
                "GitHub API rate limit reached (60 checks/hr per IP). Try again in ~{wait_mins} min, or open GitHub Releases directly."
            );
        }
        return "GitHub API rate limit reached (60 checks/hr per IP). Try again later, or open GitHub Releases directly."
            .to_string();
    }
    format!("GitHub Releases returned HTTP {status_display}")
}

pub async fn check_github_releases() -> Result<UpdateCheckResult, String> {
    let current = current_version_info();
    let client = reqwest::Client::builder()
        .redirect(trusted_github_redirect_policy())
        .timeout(Duration::from_secs(12))
        .user_agent(format!("StreamerKit/{}", current.current_version))
        .build()
        .map_err(|e| format!("Failed to initialize update HTTP client: {e}"))?;

    let cached_etag = {
        let guard = releases_cache().lock().unwrap_or_else(|e| e.into_inner());
        guard.as_ref().and_then(|c| c.etag.clone())
    };

    let mut req = client
        .get(releases_api_url())
        .header("Accept", "application/vnd.github+json");
    if let Some(etag) = cached_etag.as_deref() {
        req = req.header("If-None-Match", etag);
    }

    let resp = req
        .send()
        .await
        .map_err(|e| format!("Could not reach GitHub Releases: {e}"))?;

    if resp.status() == reqwest::StatusCode::NOT_MODIFIED {
        let mut guard = releases_cache().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(cached) = guard.as_mut() {
            cached.result.checked_at = Utc::now().to_rfc3339();
            return Ok(cached.result.clone());
        }
    }

    if !resp.status().is_success() {
        let status = resp.status();
        let remaining = resp
            .headers()
            .get("x-ratelimit-remaining")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<u64>().ok());
        let reset_unix = resp
            .headers()
            .get("x-ratelimit-reset")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<i64>().ok());
        return Err(format_github_http_error(
            status.as_u16(),
            &status.to_string(),
            remaining,
            reset_unix,
            Utc::now().timestamp(),
        ));
    }

    let response_etag = resp
        .headers()
        .get(reqwest::header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    let raw_releases: Vec<GitHubRelease> = resp
        .json()
        .await
        .map_err(|e| format!("Failed to parse GitHub Releases response: {e}"))?;

    let mut releases: Vec<ReleaseEntry> = Vec::new();
    for rel in raw_releases {
        if rel.draft {
            continue;
        }
        // Skip rolling alias tags ("latest-build", "linux-latest", "windows-latest") so only versioned builds appear in update/rollback history
        if is_rolling_release_tag(&rel.tag_name) {
            continue;
        }
        let trusted_assets: Vec<&GitHubAsset> = rel
            .assets
            .iter()
            .filter(|a| is_trusted_release_download_url(&a.browser_download_url))
            .collect();
        let asset_names: Vec<&str> = trusted_assets.iter().map(|a| a.name.as_str()).collect();
        #[cfg(target_os = "linux")]
        let asset_idx_opt =
            pick_linux_asset_index_with_order(&asset_names, &detect_linux_preferred_exts());
        #[cfg(not(target_os = "linux"))]
        let asset_idx_opt = pick_platform_asset_index(&asset_names, false);
        let Some(asset_idx) = asset_idx_opt else {
            continue;
        };
        let asset = trusted_assets[asset_idx];

        let build_number = parse_build_number(&rel.tag_name);
        let ord = compare_release_to_current(&rel.tag_name, build_number, &current);
        let is_current = ord == std::cmp::Ordering::Equal;
        let is_newer = ord == std::cmp::Ordering::Greater;
        let is_older = ord == std::cmp::Ordering::Less;

        let display_name =
            format_release_display_name(rel.name.as_deref(), &rel.tag_name, build_number);

        let asset_sha256 = parse_sha256_digest(asset.digest.as_deref());
        releases.push(ReleaseEntry {
            tag_name: rel.tag_name,
            name: display_name,
            published_at: rel.published_at.unwrap_or_default(),
            notes: rel.body.unwrap_or_default().trim().to_string(),
            asset_name: asset.name.clone(),
            asset_url: asset.browser_download_url.clone(),
            asset_size_bytes: asset.size,
            asset_sha256,
            build_number,
            is_current,
            is_newer,
            is_older,
        });
    }

    // Sort newest release first (highest semver, then build number, then publish date)
    releases.sort_by(|a, b| {
        parse_semver_tuple(&b.tag_name)
            .cmp(&parse_semver_tuple(&a.tag_name))
            .then_with(|| b.build_number.cmp(&a.build_number))
            .then_with(|| b.published_at.cmp(&a.published_at))
    });

    let latest = releases.first().cloned();
    let update_available = latest.as_ref().map(|r| r.is_newer).unwrap_or(false);

    let result = UpdateCheckResult {
        current,
        update_available,
        latest,
        releases,
        checked_at: Utc::now().to_rfc3339(),
    };

    {
        let mut guard = releases_cache().lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(CachedReleases {
            etag: response_etag,
            result: result.clone(),
        });
    }

    Ok(result)
}

static UPDATE_IN_FLIGHT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

struct UpdateInFlightGuard;

impl Drop for UpdateInFlightGuard {
    fn drop(&mut self) {
        UPDATE_IN_FLIGHT.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

#[cfg(windows)]
fn system_powershell_path() -> PathBuf {
    let sys_root = std::env::var("SystemRoot")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| r"C:\Windows".to_string());
    PathBuf::from(sys_root)
        .join("System32")
        .join("WindowsPowerShell")
        .join("v1.0")
        .join("powershell.exe")
}

/// Spawn the new binary fully detached (new session via `setsid`) with the
/// `--relaunch` marker so the child retries the single-instance flock until
/// the old process has cleanly exited (see `acquire_linux_single_instance_lock`
/// in `lib.rs`). Never exits the current process here — `install_release_version`
/// in `lib.rs` owns the clean shutdown.
#[cfg(target_os = "linux")]
fn spawn_detached_relaunch(exe_path: &std::path::Path) {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    let mut cmd = std::process::Command::new(exe_path);
    cmd.arg("--relaunch")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let _ = cmd.spawn();
}

pub async fn download_and_launch_installer(
    asset_url: &str,
    asset_name: &str,
    tag_name: &str,
    expected_sha256: Option<&str>,
) -> Result<String, String> {
    if UPDATE_IN_FLIGHT
        .compare_exchange(
            false,
            true,
            std::sync::atomic::Ordering::SeqCst,
            std::sync::atomic::Ordering::SeqCst,
        )
        .is_err()
    {
        return Err("An update installation is already in progress.".into());
    }
    let _in_flight_guard = UpdateInFlightGuard;

    if !is_valid_installer_filename(asset_name) {
        return Err("Refused update: invalid installer filename.".into());
    }
    let Some((url_tag, url_file)) = parse_trusted_release_download_url(asset_url) else {
        return Err("Refused update: untrusted release download URL.".into());
    };
    if url_tag != tag_name.trim() || url_file != asset_name.trim() {
        return Err(
            "Refused update: release tag or asset filename does not match download URL.".into(),
        );
    }
    let normalized_expected_sha = match expected_sha256.filter(|s| !s.trim().is_empty()) {
        Some(raw) => match parse_sha256_digest(Some(raw)) {
            Some(valid) => Some(valid),
            None => {
                return Err(
                    "Refused update: invalid SHA-256 digest format provided for installer.".into(),
                )
            }
        },
        None => None,
    };

    let safe_tag: String = tag_name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .take(40)
        .collect::<String>()
        .replace("..", "");
    let unique_name = if cfg!(target_os = "linux") {
        asset_name.to_string()
    } else if safe_tag.is_empty()
        || !is_valid_installer_filename(&format!("StreamerKit-Setup-{safe_tag}.exe"))
    {
        asset_name.to_string()
    } else {
        format!("StreamerKit-Setup-{safe_tag}.exe")
    };

    let client = reqwest::Client::builder()
        .redirect(trusted_github_redirect_policy())
        .timeout(Duration::from_secs(180))
        .user_agent(format!("StreamerKit/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| format!("Failed to create download client: {e}"))?;

    // Cross-check official GitHub Release metadata so callers cannot silently omit or spoof a published SHA-256 digest.
    let published_sha = fetch_published_asset_sha256(&client, tag_name, asset_name).await;
    let effective_expected_sha =
        resolve_effective_expected_sha256(normalized_expected_sha, published_sha)?;

    let mut resp = client
        .get(asset_url)
        .send()
        .await
        .map_err(|e| format!("Failed to download installer: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!(
            "Installer download failed with HTTP {}",
            resp.status()
        ));
    }

    if let Some(len) = resp.content_length() {
        if len > MAX_INSTALLER_BYTES {
            return Err(format!(
                "Refused update: installer size ({len} bytes) exceeds 250 MB safety limit."
            ));
        }
    }

    let update_dir = resolve_update_staging_dir();
    std::fs::create_dir_all(&update_dir)
        .map_err(|e| format!("Could not prepare update folder: {e}"))?;
    prune_stale_installers(&update_dir);

    let final_path: PathBuf = update_dir.join(&unique_name);
    let part_path: PathBuf = update_dir.join(format!("{unique_name}.part"));

    {
        use std::io::Write;
        let mut part_file = std::fs::File::create(&part_path)
            .map_err(|e| format!("Could not create staged installer file: {e}"))?;
        let mut hasher = Sha256Hasher::new();
        let mut total_written: u64 = 0;
        let mut header_bytes = [0u8; 2];
        let mut header_filled: usize = 0;

        loop {
            let chunk = match resp.chunk().await {
                Ok(Some(c)) => c,
                Ok(None) => break,
                Err(e) => {
                    drop(part_file);
                    let _ = std::fs::remove_file(&part_path);
                    return Err(format!("Interrupted while streaming installer bytes: {e}"));
                }
            };
            if chunk.is_empty() {
                continue;
            }
            if header_filled < 2 {
                let need = (2 - header_filled).min(chunk.len());
                header_bytes[header_filled..header_filled + need].copy_from_slice(&chunk[..need]);
                header_filled += need;
                #[cfg(windows)]
                if header_filled == 2 && (header_bytes[0] != b'M' || header_bytes[1] != b'Z') {
                    drop(part_file);
                    let _ = std::fs::remove_file(&part_path);
                    return Err("Downloaded file is not a valid Windows executable.".into());
                }
            }
            total_written = total_written.saturating_add(chunk.len() as u64);
            if total_written > MAX_INSTALLER_BYTES {
                drop(part_file);
                let _ = std::fs::remove_file(&part_path);
                return Err(
                    "Refused update: downloaded installer exceeds 250 MB safety limit.".into(),
                );
            }
            hasher.update(&chunk);
            if let Err(e) = part_file.write_all(&chunk) {
                drop(part_file);
                let _ = std::fs::remove_file(&part_path);
                return Err(format!("Could not write installer to disk: {e}"));
            }
        }

        if let Err(e) = part_file.sync_all() {
            drop(part_file);
            let _ = std::fs::remove_file(&part_path);
            return Err(format!("Could not flush installer to disk: {e}"));
        }
        drop(part_file);

        if total_written < MIN_INSTALLER_BYTES {
            let _ = std::fs::remove_file(&part_path);
            return Err(format!(
                "Downloaded installer looks incomplete ({total_written} bytes)."
            ));
        }
        #[cfg(windows)]
        if header_filled < 2 || header_bytes[0] != b'M' || header_bytes[1] != b'Z' {
            let _ = std::fs::remove_file(&part_path);
            return Err("Downloaded file is not a valid Windows executable.".into());
        }

        let computed_sha256 = hasher.finalize_hex();
        if computed_sha256 != effective_expected_sha {
            let _ = std::fs::remove_file(&part_path);
            return Err(format!(
                "Refused update: SHA-256 checksum mismatch (expected {}, got {}).",
                &effective_expected_sha[..12],
                &computed_sha256[..12]
            ));
        }
    }

    if final_path.exists() {
        let _ = std::fs::remove_file(&final_path);
    }
    if let Err(e) = std::fs::rename(&part_path, &final_path) {
        let _ = std::fs::remove_file(&part_path);
        return Err(format!("Could not finalize downloaded installer: {e}"));
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        // Inno Setup uses PrivilegesRequired=admin, so direct CreateProcessW fails with ERROR_ELEVATION_REQUIRED (740)
        // when Streamer Kit runs normally. Launch via ShellExecute (Start-Process -Verb RunAs) with path passed in env var.
        let installer_path = final_path.clone();
        let launch_res = tokio::task::spawn_blocking(move || {
            Command::new(system_powershell_path())
                .env("STREAMER_KIT_INSTALLER_PATH", &installer_path)
                .args([
                    "-NoProfile",
                    "-WindowStyle",
                    "Hidden",
                    "-Command",
                    "$ErrorActionPreference='Stop'; Start-Process -FilePath $env:STREAMER_KIT_INSTALLER_PATH -ArgumentList @('/SP-','/SILENT','/CLOSEAPPLICATIONS','/MERGETASKS=!installstreamcable,!installmiccable') -Verb RunAs",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .status()
        })
        .await
        .map_err(|e| format!("Failed to join installer launcher task: {e}"))?
        .map_err(|e| format!("Failed to launch installer: {e}"))?;

        if !launch_res.success() {
            return Err(
                "Update cancelled or Administrator permission was declined in the Windows UAC prompt."
                    .into(),
            );
        }

        Ok(format!(
            "Installer for {tag_name} launched — Streamer Kit will update and relaunch automatically."
        ))
    }

    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        use std::process::Command;

        let lower_name = final_path.to_string_lossy().to_ascii_lowercase();
        if lower_name.ends_with(".appimage") {
            let _ = std::fs::set_permissions(&final_path, std::fs::Permissions::from_mode(0o755));
            // If currently running inside an AppImage, atomically replace it in-place and relaunch.
            if let Ok(cur_appimage) = std::env::var("APPIMAGE") {
                let cur_path = PathBuf::from(cur_appimage.trim());
                if cur_path.is_file() {
                    if let Some(parent) = cur_path.parent() {
                        let staged = parent.join(format!(
                            ".streamer-kit-update-{}.AppImage",
                            std::process::id()
                        ));
                        if std::fs::copy(&final_path, &staged).is_ok() {
                            let _ = std::fs::set_permissions(
                                &staged,
                                std::fs::Permissions::from_mode(0o755),
                            );
                            if std::fs::rename(&staged, &cur_path).is_ok() {
                                spawn_detached_relaunch(&cur_path);
                                return Ok(format!(
                                    "Updated AppImage to {tag_name} — relaunching Streamer Kit..."
                                ));
                            } else {
                                let _ = std::fs::remove_file(&staged);
                            }
                        }
                    }
                }
            }
            spawn_detached_relaunch(&final_path);
            return Ok(format!(
                "Downloaded and launched {tag_name} from {}.",
                final_path.display()
            ));
        }

        if lower_name.ends_with(".deb") {
            let pkg_path = final_path.clone();
            let status = tokio::task::spawn_blocking(move || {
                Command::new("pkexec")
                    .args(["apt-get", "install", "-y", "--reinstall"])
                    .arg(&pkg_path)
                    .status()
            })
            .await
            .map_err(|e| format!("Failed to join Linux updater task: {e}"))?;

            match status {
                Ok(s) if s.success() => {
                    spawn_detached_relaunch(std::path::Path::new("/usr/bin/streamer-kit"));
                    return Ok(format!(
                        "Installed {tag_name} — relaunching Streamer Kit..."
                    ));
                }
                Ok(_) => {
                    return Err(format!(
                        "Update cancelled or admin authentication declined. Package saved at {}.",
                        final_path.display()
                    ));
                }
                Err(_) => {
                    return Ok(format!(
                        "Downloaded {tag_name} to {}. Install it via Software Center or: sudo apt install -y \"{}\"",
                        final_path.display(),
                        final_path.display()
                    ));
                }
            }
        }

        if lower_name.ends_with(".rpm") {
            let pkg_path = final_path.clone();
            let status = tokio::task::spawn_blocking(move || {
                Command::new("pkexec")
                    .args(["dnf", "install", "-y"])
                    .arg(&pkg_path)
                    .status()
            })
            .await
            .map_err(|e| format!("Failed to join Linux updater task: {e}"))?;

            match status {
                Ok(s) if s.success() => {
                    spawn_detached_relaunch(std::path::Path::new("/usr/bin/streamer-kit"));
                    return Ok(format!(
                        "Installed {tag_name} — relaunching Streamer Kit..."
                    ));
                }
                Ok(_) => {
                    return Err(format!(
                        "Update cancelled or admin authentication declined. Package saved at {}.",
                        final_path.display()
                    ));
                }
                Err(_) => {
                    return Ok(format!(
                        "Downloaded {tag_name} to {}. Install via: sudo dnf install -y \"{}\"",
                        final_path.display(),
                        final_path.display()
                    ));
                }
            }
        }

        Ok(format!(
            "Downloaded Linux update to {}.",
            final_path.display()
        ))
    }

    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Ok(format!(
            "Downloaded installer to {} (Windows required to execute).",
            final_path.display()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_trusted_urls_and_rejects_spoofing() {
        let slug = repo_slug();
        assert!(is_trusted_release_download_url(&format!(
            "https://github.com/{slug}/releases/download/v0.1.0-build.7/StreamerKit-Setup-0.1.0.exe"
        )));
        assert!(!is_trusted_release_download_url(&format!(
            "http://github.com/{slug}/releases/download/v0.1.0-build.7/StreamerKit-Setup-0.1.0.exe"
        )));
        assert!(!is_trusted_release_download_url(&format!(
            "https://evil.example/{slug}/releases/download/v1/StreamerKit-Setup-0.1.0.exe"
        )));
        assert!(!is_trusted_release_download_url(&format!(
            "https://github.com/{slug}/releases/download/v1/../../evil.exe"
        )));
        assert!(!is_trusted_release_download_url(&format!(
            "https://github.com/{slug}/releases/download/v1/not-streamer-kit.exe"
        )));
    }

    #[test]
    fn validates_installer_filenames() {
        assert!(is_valid_installer_filename("StreamerKit-Setup-0.1.0.exe"));
        assert!(!is_valid_installer_filename("../StreamerKit-Setup-0.1.0.exe"));
        assert!(!is_valid_installer_filename("StreamerKit-Setup-0.1.0.bat"));
        assert!(!is_valid_installer_filename("StreamerKit.exe"));
    }

    #[test]
    fn parses_linux_prefixed_release_tags_for_separate_linux_releases() {
        assert_eq!(parse_semver_tuple("linux-v0.1.38"), Some((0, 1, 38)));
        assert_eq!(parse_semver_tuple("LINUX-v1.2.3"), Some((1, 2, 3)));
        assert!(is_valid_release_tag("linux-v0.1.38"));
    }

    #[test]
    fn validates_linux_installer_filenames_and_rejects_scripts() {
        assert!(is_linux_installer_filename(
            "Streamer-Kit_0.1.37_amd64.AppImage"
        ));
        assert!(is_linux_installer_filename("streamer-kit_0.1.37_amd64.deb"));
        assert!(is_linux_installer_filename("streamer-kit-0.1.37-1.x86_64.rpm"));
        assert!(!is_linux_installer_filename("../evil.AppImage"));
        assert!(!is_linux_installer_filename("streamer-kit.sh"));
        assert!(!is_linux_installer_filename("random.deb"));
        assert!(!is_linux_installer_filename("streamer-kit_0.1.37_amd64.exe"));

        // Combined gate accepts both Linux packages and the Windows installer.
        assert!(is_valid_installer_filename("streamer-kit_0.1.37_amd64.deb"));
        assert!(is_valid_installer_filename("StreamerKit-Setup-0.1.0.exe"));
        assert!(!is_valid_installer_filename("streamer-kit.sh"));
    }

    #[test]
    fn picks_platform_specific_release_asset() {
        let names = [
            "streamer-kit-0.1.37-1.x86_64.rpm",
            "streamerkit-setup-0.1.37.exe",
            "streamer-kit_0.1.37_amd64.AppImage",
            "streamer-kit_0.1.37_amd64.deb",
        ];
        // Linux prefers .AppImage over .deb and .rpm; ignores .exe.
        assert_eq!(pick_platform_asset_index(&names, true), Some(2));
        // Windows picks the .exe; ignores Linux packages.
        assert_eq!(pick_platform_asset_index(&names, false), Some(1));

        let deb_first = [
            "streamer-kit_0.1.37_amd64.deb",
            "streamer-kit_0.1.37_amd64.AppImage",
        ];
        assert_eq!(pick_platform_asset_index(&deb_first, true), Some(1));

        let rpm_only = ["random.deb", "streamer-kit-0.1.37-1.x86_64.rpm"];
        assert_eq!(pick_platform_asset_index(&rpm_only, true), Some(1));
        assert_eq!(pick_platform_asset_index(&["random.deb"], true), None);

        assert_eq!(pick_platform_asset_index(&[], true), None);
        assert_eq!(pick_platform_asset_index(&["evil.exe"], false), None);

        // GitHub Releases converts "Streamer Kit_0.1.38_amd64.deb" spaces to dots.
        let tauri_dotted = [
            "Streamer.Kit_0.1.38_amd64.AppImage",
            "Streamer.Kit_0.1.38_amd64.deb",
            "Streamer.Kit-0.1.38-1.x86_64.rpm",
        ];
        assert!(is_linux_installer_filename(tauri_dotted[0]));
        assert!(is_linux_installer_filename(tauri_dotted[1]));
        assert!(is_linux_installer_filename(tauri_dotted[2]));
        assert_eq!(
            pick_linux_asset_index_with_order(&tauri_dotted, &[".deb", ".appimage", ".rpm"]),
            Some(1)
        );
        assert_eq!(
            pick_linux_asset_index_with_order(&tauri_dotted, &[".rpm", ".appimage", ".deb"]),
            Some(2)
        );
    }

    #[test]
    fn parses_and_compares_build_numbers_for_update_and_rollback() {
        assert_eq!(parse_build_number("v0.1.0-build.12"), Some(12));
        assert_eq!(parse_build_number("v0.2.0-build-3"), Some(3));
        assert_eq!(parse_build_number("latest-build"), None);

        let cur = AppVersionInfo {
            current_version: "0.1.0".into(),
            current_build_tag: "v0.1.0-build.5".into(),
            current_build_number: Some(5),
            repo_slug: repo_slug().into(),
        };
        assert_eq!(
            compare_release_to_current("v0.1.0-build.6", Some(6), &cur),
            std::cmp::Ordering::Greater
        );
        assert_eq!(
            compare_release_to_current("v0.1.0-build.5", Some(5), &cur),
            std::cmp::Ordering::Equal
        );
        assert_eq!(
            compare_release_to_current("v0.1.0-build.4", Some(4), &cur),
            std::cmp::Ordering::Less
        );
        assert_eq!(
            compare_release_to_current("v0.2.0", None, &cur),
            std::cmp::Ordering::Greater
        );
        assert!(parse_semver_tuple("v0.2.0") > parse_semver_tuple("v0.1.0-build.99"));
    }

    #[test]
    fn normalizes_release_display_names_including_truncated_legacy_titles() {
        assert_eq!(
            format_release_display_name(
                Some("Streamer Kit v0.1.0 (Build"),
                "v0.1.0-build.8",
                Some(8)
            ),
            "v0.1.0 (Build 8)"
        );
        assert_eq!(
            format_release_display_name(
                Some("Streamer Kit v0.2.0"),
                "v0.2.0",
                None
            ),
            "v0.2.0"
        );
        assert_eq!(
            format_release_display_name(Some("Streamer Kit (Build"), "custom-tag", None),
            "custom-tag"
        );
    }

    #[test]
    fn computes_standard_sha256_vectors_and_parses_github_digests() {
        let empty = Sha256Hasher::new().finalize_hex();
        assert_eq!(
            empty,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );

        let mut h_abc = Sha256Hasher::new();
        h_abc.update(b"ab");
        h_abc.update(b"c");
        assert_eq!(
            h_abc.finalize_hex(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        let mut h_multi = Sha256Hasher::new();
        let long_msg = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
        h_multi.update(&long_msg[..17]);
        h_multi.update(&long_msg[17..]);
        assert_eq!(
            h_multi.finalize_hex(),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );

        assert_eq!(
            parse_sha256_digest(Some(
                "sha256:69AE6F2179D731C78F0094FEA0123456789ABCDEF0123456789ABCDEF0123456"
            )),
            Some("69ae6f2179d731c78f0094fea0123456789abcdef0123456789abcdef0123456".to_string())
        );
        assert_eq!(parse_sha256_digest(Some("sha256:short")), None);
        assert_eq!(parse_sha256_digest(None), None);
    }

    #[test]
    fn enforces_published_digest_and_rejects_invalid_release_tags() {
        let good = "69ae6f2179d731c78f0094fea0123456789abcdef0123456789abcdef0123456".to_string();
        let other = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_string();
        assert_eq!(
            resolve_effective_expected_sha256(None, Some(good.clone())),
            Ok(good.clone())
        );
        assert_eq!(
            resolve_effective_expected_sha256(Some(good.clone()), Some(good.clone())),
            Ok(good.clone())
        );
        assert!(resolve_effective_expected_sha256(Some(other), Some(good.clone())).is_err());
        assert!(resolve_effective_expected_sha256(None, None).is_err());
        assert!(resolve_effective_expected_sha256(Some(good), None).is_err());

        assert!(is_valid_release_tag("v0.1.0-build.42"));
        assert!(!is_valid_release_tag("../evil"));
        assert!(!is_valid_release_tag("v1.0/../../foo"));
        assert!(!is_valid_release_tag(""));
    }

    #[test]
    fn validates_trusted_github_redirect_hosts() {
        assert!(is_trusted_redirect_host("github.com"));
        assert!(is_trusted_redirect_host("API.GITHUB.COM"));
        assert!(is_trusted_redirect_host("objects.githubusercontent.com"));
        assert!(is_trusted_redirect_host("release-assets.githubusercontent.com"));
        assert!(is_trusted_redirect_host("github-releases.githubusercontent.com"));
        assert!(!is_trusted_redirect_host("github.com.evil.example"));
        assert!(!is_trusted_redirect_host("evil.example"));
        assert!(!is_trusted_redirect_host("127.0.0.1"));
        assert!(!is_trusted_redirect_host(""));
    }

    #[test]
    fn formats_github_rate_limit_and_http_errors() {
        let rate_msg = format_github_http_error(403, "403 Forbidden", Some(0), Some(1_000 + 620), 1_000);
        assert!(rate_msg.contains("rate limit"));
        assert!(rate_msg.contains("~11 min"));

        let rate_429 = format_github_http_error(429, "429 Too Many Requests", None, None, 1_000);
        assert!(rate_429.contains("rate limit"));

        let plain_403 = format_github_http_error(403, "403 Forbidden", Some(42), None, 1_000);
        assert_eq!(plain_403, "GitHub Releases returned HTTP 403 Forbidden");

        let plain_500 = format_github_http_error(500, "500 Internal Server Error", None, None, 1_000);
        assert_eq!(plain_500, "GitHub Releases returned HTTP 500 Internal Server Error");

        assert!(is_rolling_release_tag("latest-build"));
        assert!(is_rolling_release_tag("linux-latest"));
        assert!(is_rolling_release_tag("LINUX-LATEST"));
        assert!(is_rolling_release_tag("windows-latest"));
        assert!(!is_rolling_release_tag("linux-v0.1.14"));
        assert!(!is_rolling_release_tag("v0.1.55"));
    }
}
