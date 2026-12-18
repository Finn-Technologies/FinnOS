//! Ed25519 + SHA-256/SHA-512 OTA manifest verifier matching `src/ota/finn_ota/manifest.py`.

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256, Sha512};

pub const SCHEMA_VERSION: u64 = 1;
const VALID_CHANNELS: &[&str] = &["stable", "beta", "dev"];
const VALID_ARCHES: &[&str] = &["x86_64", "aarch64"];

fn to_hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0x0f) as usize] as char);
    }
    s
}

pub fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    to_hex_lower(&h.finalize())
}

pub fn sha512_hex(data: &[u8]) -> String {
    let mut h = Sha512::new();
    h.update(data);
    to_hex_lower(&h.finalize())
}

/// Match Python's `ed25519.key_id(pub)` (first 16 hex chars of SHA-256 of raw 32-byte key).
pub fn key_id(pubkey_raw: &[u8; 32]) -> String {
    sha256_hex(pubkey_raw)[..16].to_owned()
}

/// Produce canonical UTF-8 JSON bytes sorted recursively by object keys,
/// omitting top-level `"signature"`, matching `canonical_manifest_bytes`.
pub fn canonical_manifest_bytes(manifest: &Value) -> Result<Vec<u8>, String> {
    let obj = manifest
        .as_object()
        .ok_or_else(|| "manifest root must be a JSON object".to_owned())?;
    let mut stripped = Map::new();
    for (k, v) in obj {
        if k != "signature" {
            stripped.insert(k.clone(), canonicalize_value(v));
        }
    }
    serde_json::to_vec(&Value::Object(stripped))
        .map_err(|e| format!("failed to serialize canonical manifest: {e}"))
}

fn canonicalize_value(v: &Value) -> Value {
    match v {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let mut sorted = Map::new();
            for k in keys {
                sorted.insert(k.clone(), canonicalize_value(&map[k]));
            }
            Value::Object(sorted)
        }
        Value::Array(items) => Value::Array(items.iter().map(canonicalize_value).collect()),
        other => other.clone(),
    }
}

fn is_hex_len(val: &Value, len: usize) -> bool {
    val.as_str()
        .is_some_and(|s| s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

pub fn validate_manifest_schema(manifest: &Value) -> Result<(), String> {
    let obj = manifest
        .as_object()
        .ok_or_else(|| "manifest root must be a JSON object".to_owned())?;

    let schema_ver = obj
        .get("schema_version")
        .and_then(|v| v.as_u64())
        .unwrap_or(1);
    if schema_ver != SCHEMA_VERSION {
        return Err(format!("unsupported manifest schema_version: {schema_ver}"));
    }

    for field in ["version", "channel", "min_version", "rollout", "artifacts", "signature"] {
        if !obj.contains_key(field) {
            return Err(format!("manifest missing required field: {field}"));
        }
    }

    let channel = obj["channel"]
        .as_str()
        .ok_or_else(|| "channel must be a string".to_owned())?;
    if !VALID_CHANNELS.contains(&channel) {
        return Err(format!("invalid channel: {channel}"));
    }

    if let Some(arch) = obj.get("arch").and_then(|v| v.as_str()) {
        if !VALID_ARCHES.contains(&arch) {
            return Err(format!("unsupported manifest arch: {arch}"));
        }
    }

    let rollout = obj["rollout"]
        .as_u64()
        .ok_or_else(|| "rollout must be integer 0..=100".to_owned())?;
    if rollout > 100 {
        return Err(format!("rollout must be 0..=100, got {rollout}"));
    }

    let artifacts = obj["artifacts"]
        .as_array()
        .ok_or_else(|| "artifacts must be a non-empty array".to_owned())?;
    if artifacts.is_empty() {
        return Err("artifacts must be non-empty".into());
    }

    let mut has_full = false;
    for (idx, art) in artifacts.iter().enumerate() {
        let ao = art
            .as_object()
            .ok_or_else(|| format!("artifact[{idx}] must be an object"))?;
        for k in ["url", "sha256", "size", "delta_from"] {
            if !ao.contains_key(k) {
                return Err(format!("artifact[{idx}] missing required field: {k}"));
            }
        }
        if ao["url"].as_str().is_none_or(|s| s.is_empty()) {
            return Err(format!("artifact[{idx}].url must be non-empty string"));
        }
        if !is_hex_len(&ao["sha256"], 64) {
            return Err(format!("artifact[{idx}].sha256 must be 64 hex chars"));
        }
        if let Some(s512) = ao.get("sha512").filter(|v| !v.is_null()) {
            if !is_hex_len(s512, 128) {
                return Err(format!("artifact[{idx}].sha512 must be 128 hex chars"));
            }
        }
        if ao["size"].as_u64().is_none_or(|s| s == 0) {
            return Err(format!("artifact[{idx}].size must be positive integer"));
        }
        if ao["delta_from"].is_null() {
            has_full = true;
        }
    }
    if !has_full {
        return Err("manifest must contain at least one full artifact (delta_from: null)".into());
    }
    Ok(())
}

/// Optional `expires_at_unix` check if present in the manifest.
pub fn check_not_expired(manifest: &Value, now_unix: u64) -> Result<(), String> {
    if let Some(exp) = manifest.get("expires_at_unix").and_then(|v| v.as_u64()) {
        if now_unix > exp {
            return Err(format!("manifest expired (expires_at_unix={exp}, now={now_unix})"));
        }
    }
    Ok(())
}

/// Decode either a raw 32-byte Ed25519 key (hex/base64) or an SPKI PEM public key.
pub fn decode_public_key_pem(pem: &str) -> Result<[u8; 32], String> {
    let b64: String = pem
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("-----"))
        .collect();
    let der = BASE64
        .decode(b64.as_bytes())
        .map_err(|e| format!("invalid PEM base64: {e}"))?;
    // Standard Ed25519 SubjectPublicKeyInfo DER prefix (12 bytes + 32-byte raw key = 44 bytes).
    const SPKI_PREFIX: [u8; 12] = [
        0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
    ];
    if der.len() == 44 && der.starts_with(&SPKI_PREFIX) {
        let mut raw = [0u8; 32];
        raw.copy_from_slice(&der[12..44]);
        return Ok(raw);
    }
    if der.len() == 32 {
        let mut raw = [0u8; 32];
        raw.copy_from_slice(&der);
        return Ok(raw);
    }
    Err(format!("unsupported Ed25519 public key length: {} bytes", der.len()))
}

fn extract_signature(sig_val: &Value) -> Result<(Option<String>, [u8; 64]), String> {
    let (kid, b64) = if let Some(obj) = sig_val.as_object() {
        if obj.get("alg").and_then(|v| v.as_str()) != Some("ed25519") {
            return Err("unsupported signature algorithm (expected ed25519)".into());
        }
        let kid = obj
            .get("key_id")
            .and_then(|v| v.as_str())
            .map(str::to_owned);
        let sig_b64 = obj
            .get("sig")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "missing signature.sig".to_owned())?;
        (kid, sig_b64)
    } else if let Some(s) = sig_val.as_str() {
        let trimmed = s.trim();
        let trimmed = trimmed.strip_prefix("ed25519:").unwrap_or(trimmed);
        (None, trimmed)
    } else {
        return Err("invalid signature field type".into());
    };
    let raw = BASE64
        .decode(b64.as_bytes())
        .map_err(|e| format!("invalid signature base64: {e}"))?;
    let bytes: [u8; 64] = raw
        .try_into()
        .map_err(|_| "Ed25519 signature must be 64 bytes".to_owned())?;
    Ok((kid, bytes))
}

pub fn verify_manifest(
    manifest: &Value,
    trusted_keys: &[[u8; 32]],
    now_unix: Option<u64>,
) -> Result<String, String> {
    validate_manifest_schema(manifest)?;
    if let Some(now) = now_unix {
        check_not_expired(manifest, now)?;
    }
    let (claimed_kid, sig_bytes) = extract_signature(&manifest["signature"])?;
    let sig = Signature::from_bytes(&sig_bytes);
    let payload = canonical_manifest_bytes(manifest)?;

    for raw_key in trusted_keys {
        let kid = key_id(raw_key);
        if let Some(ref c) = claimed_kid {
            if c != &kid {
                continue;
            }
        }
        let Ok(vk) = VerifyingKey::from_bytes(raw_key) else {
            continue;
        };
        if vk.verify(&payload, &sig).is_ok() {
            return Ok(kid);
        }
    }
    Err("manifest signature verification failed".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use serde_json::json;

    fn sign_test_manifest(signing: &SigningKey, mut manifest: Value) -> Value {
        let kid = key_id(&signing.verifying_key().to_bytes());
        manifest.as_object_mut().unwrap().remove("signature");
        let payload = canonical_manifest_bytes(&manifest).unwrap();
        let sig = signing.sign(&payload);
        manifest["signature"] = json!({
            "alg": "ed25519",
            "key_id": kid,
            "sig": BASE64.encode(sig.to_bytes()),
        });
        manifest
    }

    fn base_manifest() -> Value {
        json!({
            "schema_version": 1,
            "version": "0.5.0",
            "channel": "stable",
            "arch": "aarch64",
            "min_version": "0.4.0",
            "rollout": 100,
            "expires_at_unix": 2_000_000_000u64,
            "artifacts": [{
                "url": "https://ota.example/finnos-0.5.0.img.zst",
                "sha256": sha256_hex(b"slot-image"),
                "sha512": sha512_hex(b"slot-image"),
                "size": 1024,
                "delta_from": null
            }]
        })
    }

    #[test]
    fn verifies_valid_signed_manifest() {
        let sk = SigningKey::from_bytes(&[7u8; 32]);
        let pk = sk.verifying_key().to_bytes();
        let signed = sign_test_manifest(&sk, base_manifest());
        let matched = verify_manifest(&signed, &[pk], Some(1_900_000_000)).unwrap();
        assert_eq!(matched, key_id(&pk));
    }

    #[test]
    fn rejects_tampered_payload_wrong_key_and_expired_manifest() {
        let sk = SigningKey::from_bytes(&[7u8; 32]);
        let wrong_sk = SigningKey::from_bytes(&[9u8; 32]);
        let pk = sk.verifying_key().to_bytes();
        let wrong_pk = wrong_sk.verifying_key().to_bytes();

        let signed = sign_test_manifest(&sk, base_manifest());

        // Tampered payload
        let mut tampered = signed.clone();
        tampered["version"] = json!("0.5.1");
        assert!(verify_manifest(&tampered, &[pk], Some(1_900_000_000)).is_err());

        // Wrong key
        assert!(verify_manifest(&signed, &[wrong_pk], Some(1_900_000_000)).is_err());

        // Expired manifest
        assert!(verify_manifest(&signed, &[pk], Some(2_000_000_001)).is_err());
    }
}
