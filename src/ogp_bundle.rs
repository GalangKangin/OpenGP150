// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150 portable `.ogp` JSON preset bundle wrapper (supports optional embedded IR/NAM blobs).

use opengp150_core::crc32_ieee;
pub use opengp150_core::ogp_bundle::{
    OGP_BUNDLE_VERSION, OGP_SHARE_PREFIX, OgpSharePayload, base64url_decode, base64url_encode,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OgpBundle {
    pub payload: OgpSharePayload,
    pub embedded_ir_b64: Option<String>,
    pub embedded_nam_b64: Option<String>,
}

impl OgpBundle {
    pub fn from_payload(payload: OgpSharePayload) -> Self {
        Self {
            payload,
            embedded_ir_b64: None,
            embedded_nam_b64: None,
        }
    }

    pub fn to_json(&self) -> String {
        let share_code = self.payload.encode_share_code();
        let (nams, irs) = self.payload.required_assets();
        let name = json_escape(&self.payload.preset_name());
        let crc = crc32_ieee(share_code.as_bytes());
        let ir_field = match &self.embedded_ir_b64 {
            Some(s) => format!("\"{}\"", json_escape(s)),
            None => "null".to_string(),
        };
        let nam_field = match &self.embedded_nam_b64 {
            Some(s) => format!("\"{}\"", json_escape(s)),
            None => "null".to_string(),
        };
        format!(
            "{{\n  \"format\": \"opengp150-preset\",\n  \"schema_version\": {OGP_BUNDLE_VERSION},\n  \"preset_name\": \"{name}\",\n  \"crc32\": \"{crc:08x}\",\n  \"required_nam_slots\": {nams:?},\n  \"required_ir_slots\": {irs:?},\n  \"share_code\": \"{share_code}\",\n  \"embedded_ir_b64\": {ir_field},\n  \"embedded_nam_b64\": {nam_field}\n}}"
        )
    }

    pub fn from_json(text: &str) -> Result<Self, String> {
        let fmt = json_find_str(text, "format").unwrap_or_default();
        if fmt != "opengp150-preset" {
            return Err("Not an OpenGP150 .ogp preset bundle".to_string());
        }
        let share_code =
            json_find_str(text, "share_code").ok_or_else(|| "Missing share_code in .ogp".to_string())?;
        if let Some(crc_hex) = json_find_str(text, "crc32") {
            let expected =
                u32::from_str_radix(crc_hex.trim(), 16).map_err(|_| "Invalid crc32 hex".to_string())?;
            if crc32_ieee(share_code.as_bytes()) != expected {
                return Err("Bundle CRC32 mismatch".to_string());
            }
        }
        let payload = OgpSharePayload::decode_share_code(&share_code).map_err(|e| e.to_string())?;
        let embedded_ir_b64 = json_find_str(text, "embedded_ir_b64");
        let embedded_nam_b64 = json_find_str(text, "embedded_nam_b64");
        Ok(Self {
            payload,
            embedded_ir_b64,
            embedded_nam_b64,
        })
    }

    /// Checks missing NAM/IR assets (suppressing warnings for assets embedded in this bundle).
    pub fn check_missing_assets(&self, nam_occupied: &[bool], ir_occupied: &[bool]) -> Vec<String> {
        let (nams, irs) = self.payload.required_assets();
        let mut missing = Vec::new();
        if self.embedded_nam_b64.is_none() {
            for s in nams {
                let idx = (s as usize).saturating_sub(1);
                if !nam_occupied.get(idx).copied().unwrap_or(false) {
                    missing.push(format!("NAM Slot {s} is empty (load in Vault)"));
                }
            }
        }
        if self.embedded_ir_b64.is_none() {
            for s in irs {
                let idx = (s as usize).saturating_sub(1);
                if !ir_occupied.get(idx).copied().unwrap_or(false) {
                    missing.push(format!("Cab IR Slot {s} is empty (load in Vault)"));
                }
            }
        }
        missing
    }
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

fn json_find_str(text: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let idx = text.find(&needle)?;
    let after_key = text[idx + needle.len()..].trim_start();
    let after_colon = after_key.strip_prefix(':')?.trim_start();
    if after_colon.starts_with("null") {
        return None;
    }
    let body = after_colon.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = body.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                other => out.push(other),
            }
        } else if c == '"' {
            return Some(out);
        } else {
            out.push(c);
        }
    }
    None
}
