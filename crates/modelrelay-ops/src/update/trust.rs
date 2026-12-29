//! Ed25519 signature verification, key rotation keyring, and signing helper.
use crate::{
    OpsResult,
    fs_safe::{digest, is_hex64, valid_id},
    update::manifest::{SignatureEnvelope, UPDATE_SCHEMA},
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};

/// Compiled-in production Ed25519 release verification keyring (`key_id`, 32-byte public key).
///
/// Multiple entries allow seamless key rotation across releases.
pub const PROD_KEYRING: &[(&str, [u8; 32])] = &[(
    "release-2026-01",
    [
        0xe6, 0x1d, 0xb3, 0x17, 0x5b, 0x14, 0xd5, 0xc4, 0xf3, 0xf7, 0xdf, 0xf7, 0x0e, 0xc0, 0xc0,
        0x12, 0x33, 0x68, 0x0c, 0xdf, 0x7c, 0xcb, 0x00, 0xfd, 0x05, 0xb2, 0xc0, 0x20, 0xe6, 0xb0,
        0xf8, 0x73,
    ],
)];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedSignature {
    pub key_id: String,
    pub manifest_sha256: String,
}

pub fn encode_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub fn decode_hex32(hex: &str) -> OpsResult<[u8; 32]> {
    let trimmed = hex.trim();
    if trimmed.len() != 64 {
        return Err("expected 64-character hex Ed25519 key".to_owned());
    }
    let mut out = [0u8; 32];
    for (i, slot) in out.iter_mut().enumerate() {
        let byte = u8::from_str_radix(&trimmed[i * 2..i * 2 + 2], 16)
            .map_err(|_| "invalid hex byte in Ed25519 key".to_owned())?;
        *slot = byte;
    }
    Ok(out)
}

/// Resolve the active verification keyring.
///
/// Release builds (`#[cfg(not(any(test, debug_assertions)))]`) strictly return [`PROD_KEYRING`]
/// with zero environment-variable override surface. Debug/test builds accept comma-separated
/// `MODELRELAY_TEST_UPDATE_PUBKEY=<key_id>:<64-hex>[,<key_id2>:<64-hex>]` for offline tests.
pub fn active_keyring() -> OpsResult<Vec<(String, [u8; 32])>> {
    #[cfg(any(test, debug_assertions))]
    {
        if let Ok(raw) = std::env::var("MODELRELAY_TEST_UPDATE_PUBKEY")
            && !raw.trim().is_empty()
        {
            let mut keys = Vec::new();
            for item in raw.split(',') {
                let item = item.trim();
                if item.is_empty() {
                    continue;
                }
                let (id, hex) = item.split_once(':').ok_or_else(|| {
                    "MODELRELAY_TEST_UPDATE_PUBKEY entries must be '<key_id>:<64-hex>'".to_owned()
                })?;
                if !valid_id(id) {
                    return Err(format!("invalid test key_id '{id}'"));
                }
                keys.push((id.to_owned(), decode_hex32(hex)?));
            }
            if !keys.is_empty() {
                return Ok(keys);
            }
        }
    }
    Ok(PROD_KEYRING
        .iter()
        .map(|(id, pk)| ((*id).to_owned(), *pk))
        .collect())
}

/// Verify raw `release-manifest.json` bytes against `release-manifest.json.sig` and a keyring.
pub fn verify_manifest_signature(
    raw_manifest: &[u8],
    raw_sig: &[u8],
    keyring: &[(String, [u8; 32])],
) -> OpsResult<VerifiedSignature> {
    if keyring.is_empty() {
        return Err(
            "no trusted release signing public keys are configured in this build".to_owned(),
        );
    }
    let env: SignatureEnvelope = serde_json::from_slice(raw_sig)
        .map_err(|e| format!("invalid release-manifest.json.sig: {e}"))?;
    if env.schema != UPDATE_SCHEMA {
        return Err(format!("unsupported signature schema {}", env.schema));
    }
    if env.algorithm != "ed25519" {
        return Err(format!(
            "unsupported signature algorithm '{}'",
            env.algorithm
        ));
    }
    if !valid_id(&env.key_id) {
        return Err(format!("invalid signature key_id '{}'", env.key_id));
    }
    if !is_hex64(&env.manifest_sha256) {
        return Err("invalid manifest_sha256 in signature envelope".to_owned());
    }
    let actual_sha = digest(raw_manifest)?;
    if actual_sha != env.manifest_sha256 {
        return Err("release manifest SHA-256 does not match signature envelope".to_owned());
    }
    let (_, pk_bytes) = keyring
        .iter()
        .find(|(id, _)| id == &env.key_id)
        .ok_or_else(|| format!("untrusted release signing key_id '{}'", env.key_id))?;
    let sig_vec = BASE64
        .decode(env.signature_b64.trim())
        .map_err(|_| "invalid base64 in release signature".to_owned())?;
    let sig_bytes: [u8; 64] = sig_vec
        .try_into()
        .map_err(|_| "release signature must be exactly 64 bytes".to_owned())?;
    let verifying_key = VerifyingKey::from_bytes(pk_bytes)
        .map_err(|_| "invalid compiled Ed25519 public key".to_owned())?;
    let signature = Signature::from_bytes(&sig_bytes);
    verifying_key
        .verify_strict(raw_manifest, &signature)
        .map_err(|_| "Ed25519 signature verification failed for release manifest".to_owned())?;
    Ok(VerifiedSignature {
        key_id: env.key_id,
        manifest_sha256: actual_sha,
    })
}

/// Sign raw `release-manifest.json` bytes with an Ed25519 32-byte private seed.
pub fn sign_manifest_bytes(
    raw_manifest: &[u8],
    key_id: &str,
    seed: &[u8; 32],
) -> OpsResult<SignatureEnvelope> {
    if !valid_id(key_id) {
        return Err(format!("invalid key_id '{key_id}'"));
    }
    let signing_key = SigningKey::from_bytes(seed);
    let signature = signing_key.sign(raw_manifest);
    let manifest_sha256 = digest(raw_manifest)?;
    Ok(SignatureEnvelope {
        schema: UPDATE_SCHEMA,
        algorithm: "ed25519".to_owned(),
        key_id: key_id.to_owned(),
        manifest_sha256,
        signature_b64: BASE64.encode(signature.to_bytes()),
    })
}

/// Derive the 32-byte Ed25519 public key from a 32-byte seed.
pub fn public_key_from_seed(seed: &[u8; 32]) -> [u8; 32] {
    SigningKey::from_bytes(seed).verifying_key().to_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prod_keyring_contains_valid_ed25519_keys() {
        assert!(!PROD_KEYRING.is_empty());
        for (id, pk) in PROD_KEYRING {
            assert!(valid_id(id));
            assert!(VerifyingKey::from_bytes(pk).is_ok());
        }
        assert_eq!(
            encode_hex(&PROD_KEYRING[0].1),
            "e61db3175b14d5c4f3f7dff70ec0c01233680cdf7ccb00fd05b2c020e6b0f873"
        );
    }
}
