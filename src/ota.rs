// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150 — GitHub Releases OTA checker, streaming downloader, and SHA-256 verifier.

use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::time::Duration;

use crate::firmware::FirmwarePackage;

pub const GITHUB_RELEASES_LATEST_URL: &str =
    "https://api.github.com/repos/GalangKangin/OpenGP150/releases/latest";
pub const GITHUB_RELEASES_LIST_URL: &str =
    "https://api.github.com/repos/GalangKangin/OpenGP150/releases?per_page=1";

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

fn parse_ver_tuple(ver: &str) -> ((u64, u64, u64), u8, u64) {
    let clean = ver.trim().trim_start_matches(['v', 'V']);
    let (core, pre) = match clean.split_once('-') {
        Some((c, p)) => (c, p),
        None => (clean, ""),
    };
    let mut nums = core.split('.').map(|s| s.parse::<u64>().unwrap_or(0));
    let maj = nums.next().unwrap_or(0);
    let min = nums.next().unwrap_or(0);
    let pat = nums.next().unwrap_or(0);

    // Ranking: stable ("" => tier 4) > rc (3) > beta (2) > alpha (1) > other (0), plus hotfix.N
    let lower = pre.to_ascii_lowercase();
    let tier = if lower.is_empty() {
        4
    } else if lower.contains("rc") {
        3
    } else if lower.contains("beta") {
        2
    } else if lower.contains("alpha") {
        1
    } else {
        0
    };
    let hotfix = lower
        .rsplit('.')
        .next()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    ((maj, min, pat), tier, hotfix)
}

pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    parse_ver_tuple(candidate) > parse_ver_tuple(current)
}

pub fn parse_github_release_json(json_str: &str) -> Result<OtaReleaseInfo, String> {
    let val: serde_json::Value =
        serde_json::from_str(json_str).map_err(|e| format!("Invalid GitHub JSON: {e}"))?;
    let obj = if let Some(arr) = val.as_array() {
        arr.first()
            .ok_or_else(|| "No GitHub releases published yet".to_string())?
    } else {
        &val
    };
    let tag_name = obj
        .get("tag_name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "GitHub release missing tag_name".to_string())?
        .to_string();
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

    Ok(OtaReleaseInfo {
        tag_name,
        version,
        name,
        html_url,
        published_at,
        body,
        firmware_asset,
        sha256_asset,
        windows_asset,
        macos_asset,
        android_asset,
    })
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

fn ota_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(30))
        .build()
}

pub fn check_latest_github_release() -> Result<OtaReleaseInfo, String> {
    let agent = ota_agent();
    let resp = match agent
        .get(GITHUB_RELEASES_LATEST_URL)
        .set("User-Agent", "OpenGP150-Suite")
        .set("Accept", "application/vnd.github+json")
        .call()
    {
        Ok(r) => r,
        Err(ureq::Error::Status(404, _)) => agent
            .get(GITHUB_RELEASES_LIST_URL)
            .set("User-Agent", "OpenGP150-Suite")
            .set("Accept", "application/vnd.github+json")
            .call()
            .map_err(|e| format!("GitHub OTA check failed: {e}"))?,
        Err(e) => return Err(format!("GitHub OTA check failed: {e}")),
    };
    let text = resp
        .into_string()
        .map_err(|e| format!("Failed to read GitHub OTA response: {e}"))?;
    parse_github_release_json(&text)
}

pub fn download_release_firmware_with_progress(
    release: &OtaReleaseInfo,
    mut on_progress: impl FnMut(f32, &str),
) -> Result<(PathBuf, FirmwarePackage), String> {
    let fw_asset = release
        .firmware_asset
        .as_ref()
        .ok_or_else(|| format!("Release {} has no OpenGP150-FW-*.bin asset", release.tag_name))?;
    let agent = ota_agent();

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
