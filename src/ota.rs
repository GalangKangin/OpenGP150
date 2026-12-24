// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150 — GitHub Releases OTA checker, streaming downloader, and SHA-256 verifier.

use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::time::Duration;

use crate::firmware::FirmwarePackage;

pub const GITHUB_RELEASES_LIST_URL: &str =
    "https://api.github.com/repos/GalangKangin/OpenGP150/releases?per_page=15";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtaAsset {
    pub name: String,
    pub download_url: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtaReleaseInfo {
    pub tag_name: String,
    pub version: String,
    pub name: String,
    pub html_url: String,
    pub published_at: String,
    pub body: String,
    pub build_id: Option<u32>,
    pub git_hash: Option<String>,
    pub firmware_asset: Option<OtaAsset>,
    pub sha256_asset: Option<OtaAsset>,
    pub windows_asset: Option<OtaAsset>,
    pub macos_asset: Option<OtaAsset>,
    pub android_asset: Option<OtaAsset>,
}

/// Computes standard FIPS 180-4 SHA-256 digest of `data`.
pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

pub fn sha256_hex(data: &[u8]) -> String {
    let digest = sha256_bytes(data);
    let mut s = String::with_capacity(64);
    for b in digest {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

pub fn parse_sha256sums(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.splitn(2, char::is_whitespace);
        let Some(hash) = parts.next().map(str::trim) else {
            continue;
        };
        let Some(rest) = parts.next().map(str::trim) else {
            continue;
        };
        let file = rest.trim_start_matches('*').trim();
        if hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) && !file.is_empty() {
            out.push((file.to_string(), hash.to_ascii_lowercase()));
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OtaCheckState {
    Disconnected,
    Idle {
        installed_version: String,
    },
    Checking {
        installed_version: String,
    },
    UpToDate {
        installed_version: String,
        latest_version: String,
        installed_build_id: u32,
    },
    UpdateAvailable {
        installed_version: String,
        release: OtaReleaseInfo,
    },
    CheckError {
        installed_version: String,
        reason: String,
    },
}

/// Returns `true` ONLY when the device firmware is confirmed outdated compared to the latest release.
pub fn should_show_ota_update_button(state: &OtaCheckState) -> bool {
    matches!(state, OtaCheckState::UpdateAvailable { .. })
}

/// Parses `build_id: <u32>` and `commit: <hex>` markers from a GitHub Release body.
pub fn parse_release_identity(body: &str) -> (Option<u32>, Option<String>) {
    let mut build_id = None;
    let mut git_hash = None;
    for line in body.lines() {
        let lower = line.trim().to_ascii_lowercase();
        if build_id.is_none()
            && let Some(pos) = lower.find("build_id:")
        {
            let rest = lower[pos + 9..].trim();
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(v) = digits.parse::<u32>()
                && v > 0
            {
                build_id = Some(v);
            }
        }
        if git_hash.is_none()
            && let Some(pos) = lower.find("commit:")
        {
            let rest = lower[pos + 7..].trim();
            let hex: String = rest.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
            if hex.len() >= 7 {
                git_hash = Some(hex);
            }
        }
    }
    (build_id, git_hash)
}

/// Evaluates update availability prioritizing monotonic `build_id`, then `git_hash`, then SemVer+hotfix.
pub fn evaluate_ota_check_with_identity(
    installed_version: &str,
    installed_build_id: u32,
    installed_git_hash: Option<&str>,
    res: Result<OtaReleaseInfo, String>,
) -> OtaCheckState {
    let installed = installed_version.trim().trim_start_matches(['v', 'V']).to_string();
    match res {
        Ok(release) => {
            let update_needed = if installed_build_id > 0
                && let Some(rel_bid) = release.build_id
            {
                rel_bid > installed_build_id
            } else if let (Some(dev_h), Some(rel_h)) = (
                installed_git_hash.map(|s| s.trim().to_ascii_lowercase()).filter(|s| s.len() >= 7),
                release.git_hash.as_deref().map(|s| s.trim().to_ascii_lowercase()).filter(|s| s.len() >= 7),
            ) && (dev_h.starts_with(&rel_h[..7]) || rel_h.starts_with(&dev_h[..7]))
            {
                false
            } else {
                is_newer_version(&installed, &release.version)
            };
            if update_needed {
                OtaCheckState::UpdateAvailable {
                    installed_version: installed,
                    release,
                }
            } else {
                OtaCheckState::UpToDate {
                    installed_version: installed,
                    latest_version: release.version,
                    installed_build_id,
                }
            }
        }
        Err(reason) => OtaCheckState::CheckError {
            installed_version: installed,
            reason,
        },
    }
}

/// Returns `true` when `release` is strictly newer than the installed identity
/// (prioritizing monotonic `build_id`, then `git_hash`, then SemVer+hotfix).
pub fn is_update_available_with_identity(
    installed_version: &str,
    installed_build_id: u32,
    installed_git_hash: Option<&str>,
    release: &OtaReleaseInfo,
) -> bool {
    matches!(
        evaluate_ota_check_with_identity(
            installed_version,
            installed_build_id,
            installed_git_hash,
            Ok(release.clone()),
        ),
        OtaCheckState::UpdateAvailable { .. }
    )
}

/// Maps a GitHub release query result into `UpToDate`, `UpdateAvailable`, or `CheckError`.
pub fn evaluate_ota_check_result(
    installed_version: &str,
    res: Result<OtaReleaseInfo, String>,
) -> OtaCheckState {
    evaluate_ota_check_with_identity(installed_version, 0, None, res)
}

fn is_hotfix_prefix(s: &str) -> Option<&str> {
    if s.len() >= 6 && s[..6].eq_ignore_ascii_case("hotfix") {
        let rest = &s[6..];
        match rest.as_bytes().first() {
            None | Some(b'.') | Some(b'-') => Some(rest),
            Some(b) if b.is_ascii_digit() => Some(rest),
            _ => None,
        }
    } else {
        None
    }
}

fn parse_hotfix_ids(rest: &str) -> Vec<&str> {
    let trimmed = rest.trim_start_matches(['.', '-']);
    if trimmed.is_empty() {
        Vec::new()
    } else {
        trimmed
            .split(['.', '-'])
            .filter(|s| !s.is_empty())
            .collect()
    }
}

fn split_hotfix_suffix(suffix: &str) -> (Option<Vec<&str>>, Option<Vec<&str>>) {
    if let Some(rest) = is_hotfix_prefix(suffix) {
        return (None, Some(parse_hotfix_ids(rest)));
    }
    for (idx, b) in suffix.bytes().enumerate() {
        if b == b'-'
            && let Some(rest) = is_hotfix_prefix(&suffix[idx + 1..])
        {
            let pre_part = &suffix[..idx];
            let pre_ids = if pre_part.is_empty() {
                None
            } else {
                Some(pre_part.split('.').collect())
            };
            return (pre_ids, Some(parse_hotfix_ids(rest)));
        }
    }
    (Some(suffix.split('.').collect()), None)
}

fn parse_semver_parts(ver: &str) -> ((u64, u64, u64), Option<Vec<&str>>, Option<Vec<&str>>) {
    let no_v = ver.trim().trim_start_matches(['v', 'V']);
    let no_build = no_v.split_once('+').map_or(no_v, |(before, _)| before);
    let (core, suffix_opt) = match no_build.split_once('-') {
        Some((c, p)) if !p.is_empty() => (c, Some(p)),
        Some((c, _)) => (c, None),
        None => (no_build, None),
    };
    let mut nums = core.split('.').map(|s| s.parse::<u64>().unwrap_or(0));
    let maj = nums.next().unwrap_or(0);
    let min = nums.next().unwrap_or(0);
    let pat = nums.next().unwrap_or(0);
    let (pre_ids, hotfix_ids) = match suffix_opt {
        Some(suffix) => split_hotfix_suffix(suffix),
        None => (None, None),
    };
    ((maj, min, pat), pre_ids, hotfix_ids)
}

fn cmp_prerelease_id(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let a_num = !a.is_empty() && a.bytes().all(|c| c.is_ascii_digit());
    let b_num = !b.is_empty() && b.bytes().all(|c| c.is_ascii_digit());
    match (a_num, b_num) {
        (true, true) => {
            let av = a.parse::<u128>().unwrap_or(0);
            let bv = b.parse::<u128>().unwrap_or(0);
            av.cmp(&bv)
        }
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (false, false) => a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()),
    }
}

/// SemVer 2.0 comparator supporting pre-release suffixes (`-alpha`, `-beta`, `-rc.1`)
/// and post-release hotfix suffixes (`-hotfix.1`, `-alpha-hotfix.3`), where `-hotfix.N`
/// sorts strictly AFTER its corresponding base release.
pub fn compare_semver(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let ((amaj, amin, apat), apre, ahf) = parse_semver_parts(a);
    let ((bmaj, bmin, bpat), bpre, bhf) = parse_semver_parts(b);
    let core_cmp = (amaj, amin, apat).cmp(&(bmaj, bmin, bpat));
    if core_cmp != Ordering::Equal {
        return core_cmp;
    }
    let pre_cmp = match (apre, bpre) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater, // stable > pre-release
        (Some(_), None) => Ordering::Less,
        (Some(a_ids), Some(b_ids)) => {
            let mut ord = Ordering::Equal;
            for (ai, bi) in a_ids.iter().zip(b_ids.iter()) {
                let c = cmp_prerelease_id(ai, bi);
                if c != Ordering::Equal {
                    ord = c;
                    break;
                }
            }
            if ord == Ordering::Equal {
                a_ids.len().cmp(&b_ids.len())
            } else {
                ord
            }
        }
    };
    if pre_cmp != Ordering::Equal {
        return pre_cmp;
    }
    match (ahf, bhf) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Less, // hotfix > base release
        (Some(_), None) => Ordering::Greater,
        (Some(a_ids), Some(b_ids)) => {
            for (ai, bi) in a_ids.iter().zip(b_ids.iter()) {
                let c = cmp_prerelease_id(ai, bi);
                if c != Ordering::Equal {
                    return c;
                }
            }
            a_ids.len().cmp(&b_ids.len())
        }
    }
}

pub fn is_newer_version(installed: &str, candidate: &str) -> bool {
    compare_semver(candidate, installed) == std::cmp::Ordering::Greater
}

fn parse_single_release_obj(obj: &serde_json::Value) -> Option<OtaReleaseInfo> {
    if obj.get("draft").and_then(|v| v.as_bool()).unwrap_or(false) {
        return None;
    }
    let tag_name = obj
        .get("tag_name")
        .and_then(|v| v.as_str())?
        .trim()
        .to_string();
    if tag_name.is_empty() {
        return None;
    }
    let version = tag_name.trim_start_matches(['v', 'V']).to_string();
    let name = obj
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or(&tag_name)
        .to_string();
    let html_url = obj
        .get("html_url")
        .and_then(|v| v.as_str())
        .unwrap_or("https://github.com/GalangKangin/OpenGP150/releases")
        .to_string();
    let published_at = obj
        .get("published_at")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let body = obj
        .get("body")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let mut firmware_asset = None;
    let mut sha256_asset = None;
    let mut windows_asset = None;
    let mut macos_asset = None;
    let mut android_asset = None;

    if let Some(assets) = obj.get("assets").and_then(|v| v.as_array()) {
        for a in assets {
            let Some(aname) = a.get("name").and_then(|v| v.as_str()) else {
                continue;
            };
            let Some(url) = a.get("browser_download_url").and_then(|v| v.as_str()) else {
                continue;
            };
            let size = a.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
            let item = OtaAsset {
                name: aname.to_string(),
                download_url: url.to_string(),
                size,
            };
            if aname.starts_with("OpenGP150-FW-") && aname.ends_with(".bin") {
                firmware_asset = Some(item);
            } else if aname.eq_ignore_ascii_case("SHA256SUMS.txt") {
                sha256_asset = Some(item);
            } else if aname.contains("windows") && aname.ends_with(".zip") {
                windows_asset = Some(item);
            } else if aname.contains("macos") && aname.ends_with(".zip") {
                macos_asset = Some(item);
            } else if aname.ends_with(".apk") {
                android_asset = Some(item);
            }
        }
    }

    firmware_asset.as_ref()?;

    let (build_id, git_hash) = parse_release_identity(&body);

    Some(OtaReleaseInfo {
        tag_name,
        version,
        name,
        html_url,
        published_at,
        body,
        build_id,
        git_hash,
        firmware_asset,
        sha256_asset,
        windows_asset,
        macos_asset,
        android_asset,
    })
}

pub fn parse_github_releases_json(json_str: &str) -> Result<OtaReleaseInfo, String> {
    let val: serde_json::Value =
        serde_json::from_str(json_str).map_err(|e| format!("Invalid GitHub JSON: {e}"))?;
    let mut best: Option<OtaReleaseInfo> = None;
    if let Some(arr) = val.as_array() {
        for obj in arr {
            if let Some(cand) = parse_single_release_obj(obj) {
                let take = match &best {
                    None => true,
                    Some(cur) => compare_semver(&cand.version, &cur.version) == std::cmp::Ordering::Greater,
                };
                if take {
                    best = Some(cand);
                }
            }
        }
    } else if let Some(cand) = parse_single_release_obj(&val) {
        best = Some(cand);
    }
    best.ok_or_else(|| "No published OpenGP150 firmware releases found".to_string())
}

pub fn parse_github_release_json(json_str: &str) -> Result<OtaReleaseInfo, String> {
    parse_github_releases_json(json_str)
}

pub fn ota_cache_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        return PathBuf::from(local).join("OpenGP150").join("ota");
    }
    #[cfg(not(target_os = "windows"))]
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".cache").join("opengp150").join("ota");
    }
    std::env::temp_dir().join("opengp150-ota")
}

fn ota_check_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(8))
        .timeout_read(Duration::from_secs(8))
        .build()
}

fn ota_download_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(8))
        .timeout_read(Duration::from_secs(30))
        .build()
}

pub fn check_latest_github_release() -> Result<OtaReleaseInfo, String> {
    let agent = ota_check_agent();
    let resp = agent
        .get(GITHUB_RELEASES_LIST_URL)
        .set("User-Agent", "OpenGP150-Suite")
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("GitHub OTA check failed: {e}"))?;
    let text = resp
        .into_string()
        .map_err(|e| format!("Failed to read GitHub OTA response: {e}"))?;
    parse_github_releases_json(&text)
}

pub fn download_release_firmware_with_progress(
    release: &OtaReleaseInfo,
    mut on_progress: impl FnMut(f32, &str),
) -> Result<(PathBuf, FirmwarePackage), String> {
    let fw_asset = release
        .firmware_asset
        .as_ref()
        .ok_or_else(|| format!("Release {} has no OpenGP150-FW-*.bin asset", release.tag_name))?;
    let agent = ota_download_agent();

    on_progress(0.02, &format!("Downloading {}...", fw_asset.name));
    let resp = agent
        .get(&fw_asset.download_url)
        .set("User-Agent", "OpenGP150-Suite")
        .call()
        .map_err(|e| format!("Firmware OTA download failed: {e}"))?;

    let content_len = resp
        .header("Content-Length")
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(fw_asset.size);

    let mut reader = resp.into_reader();
    let mut bin_bytes = Vec::with_capacity(content_len.min(4 * 1024 * 1024) as usize);
    let mut buf = [0u8; 8192];
    let mut downloaded: u64 = 0;
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("OTA download read failed: {e}"))?;
        if n == 0 {
            break;
        }
        bin_bytes.extend_from_slice(&buf[..n]);
        downloaded += n as u64;
        if content_len > 0 {
            let frac = (downloaded as f32 / content_len as f32).clamp(0.0, 1.0);
            on_progress(
                0.04 + 0.82 * frac,
                &format!(
                    "Downloading {} ({:.0} / {:.0} KB)...",
                    fw_asset.name,
                    downloaded as f32 / 1024.0,
                    content_len as f32 / 1024.0
                ),
            );
        } else {
            on_progress(
                0.45,
                &format!("Downloading {} ({:.0} KB)...", fw_asset.name, downloaded as f32 / 1024.0),
            );
        }
    }

    if let Some(sha_asset) = &release.sha256_asset {
        on_progress(0.89, "Verifying SHA-256 checksum...");
        if let Ok(sha_resp) = agent
            .get(&sha_asset.download_url)
            .set("User-Agent", "OpenGP150-Suite")
            .call()
            && let Ok(sha_txt) = sha_resp.into_string()
        {
            let sums = parse_sha256sums(&sha_txt);
            if let Some((_, expected_hex)) = sums.iter().find(|(name, _)| name == &fw_asset.name) {
                let actual_hex = sha256_hex(&bin_bytes);
                if &actual_hex != expected_hex {
                    return Err(format!(
                        "SHA-256 mismatch for {}: expected {}, got {}",
                        fw_asset.name, expected_hex, actual_hex
                    ));
                }
            }
        }
    }

    on_progress(0.94, "Running HTFW CRC-16 & hardware preflight...");
    let pkg = FirmwarePackage::parse(&bin_bytes)?;
    let report = pkg.preflight();
    if !report.hardware_flash_allowed {
        return Err(format!(
            "Downloaded OTA package failed hardware preflight: {}",
            report.blocking_reasons.join("; ")
        ));
    }

    let dir = ota_cache_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("Create OTA cache dir failed: {e}"))?;
    let safe_name: String = fw_asset
        .name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect();
    let out_path = dir.join(safe_name);
    fs::write(&out_path, &bin_bytes).map_err(|e| format!("Save OTA .bin failed: {e}"))?;
    on_progress(1.0, &format!("Verified {} ready to flash.", fw_asset.name));
    Ok((out_path, pkg))
}
