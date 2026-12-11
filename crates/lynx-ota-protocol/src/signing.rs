use std::collections::HashMap;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use ed25519_dalek::{Signature, Signer};
use serde::{Deserialize, Serialize};

pub use ed25519_dalek::{SigningKey, VerifyingKey};

use crate::{Manifest, ProtocolError};

/// A manifest plus a detached Ed25519 signature over `payload`'s UTF-8 bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedManifest {
    /// The manifest serialized as JSON. Kept as a string so the signed bytes
    /// survive re-serialization unchanged.
    pub payload: String,
    pub key_id: String,
    /// Base64 (standard alphabet) Ed25519 signature.
    pub signature: String,
}

impl SignedManifest {
    pub fn sign(
        manifest: &Manifest,
        key_id: &str,
        key: &SigningKey,
    ) -> Result<Self, ProtocolError> {
        manifest.validate()?;
        let payload = serde_json::to_string(manifest)?;
        let signature = key.sign(payload.as_bytes());
        Ok(Self {
            payload,
            key_id: key_id.to_owned(),
            signature: B64.encode(signature.to_bytes()),
        })
    }

    /// Checks the signature against `keys`, then parses and validates the
    /// manifest. Only a manifest returned from here should be trusted.
    pub fn verify(&self, keys: &TrustedKeys) -> Result<Manifest, ProtocolError> {
        let key = keys
            .get(&self.key_id)
            .ok_or_else(|| ProtocolError::UnknownKey(self.key_id.clone()))?;
        let sig_bytes = B64
            .decode(&self.signature)
            .map_err(|_| ProtocolError::BadSignature)?;
        let sig = Signature::from_slice(&sig_bytes).map_err(|_| ProtocolError::BadSignature)?;
        key.verify_strict(self.payload.as_bytes(), &sig)
            .map_err(|_| ProtocolError::BadSignature)?;
        let manifest: Manifest = serde_json::from_str(&self.payload)?;
        manifest.validate()?;
        Ok(manifest)
    }
}

/// Public keys the verifier accepts, by key id. Shipping more than one lets
/// you rotate signing keys without an app store release.
#[derive(Debug, Clone, Default)]
pub struct TrustedKeys(HashMap<String, VerifyingKey>);

impl TrustedKeys {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, key_id: impl Into<String>, key: VerifyingKey) {
        self.0.insert(key_id.into(), key);
    }

    pub fn insert_base64(
        &mut self,
        key_id: impl Into<String>,
        public_key_b64: &str,
    ) -> Result<(), ProtocolError> {
        self.insert(key_id, decode_public_key(public_key_b64)?);
        Ok(())
    }

    pub fn get(&self, key_id: &str) -> Option<&VerifyingKey> {
        self.0.get(key_id)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Parses `id1=BASE64,id2=BASE64`.
    pub fn parse_list(list: &str) -> Result<Self, ProtocolError> {
        let mut keys = Self::new();
        for item in list.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let (id, key) = item.split_once('=').ok_or_else(|| {
                ProtocolError::BadKey(format!("expected key_id=BASE64, got `{item}`"))
            })?;
            keys.insert_base64(id.trim(), key.trim())?;
        }
        Ok(keys)
    }
}

pub fn generate_signing_key() -> SigningKey {
    let mut seed = [0u8; 32];
    getrandom::getrandom(&mut seed).expect("OS random number generator unavailable");
    SigningKey::from_bytes(&seed)
}

pub fn encode_signing_key(key: &SigningKey) -> String {
    B64.encode(key.to_bytes())
}

pub fn decode_signing_key(b64: &str) -> Result<SigningKey, ProtocolError> {
    let bytes: [u8; 32] = B64
        .decode(b64.trim())
        .ok()
        .and_then(|v| v.try_into().ok())
        .ok_or_else(|| ProtocolError::BadKey("private key must be 32 bytes of base64".into()))?;
    Ok(SigningKey::from_bytes(&bytes))
}

pub fn encode_public_key(key: &VerifyingKey) -> String {
    B64.encode(key.to_bytes())
}

pub fn decode_public_key(b64: &str) -> Result<VerifyingKey, ProtocolError> {
    let bytes: [u8; 32] = B64
        .decode(b64.trim())
        .ok()
        .and_then(|v| v.try_into().ok())
        .ok_or_else(|| ProtocolError::BadKey("public key must be 32 bytes of base64".into()))?;
    VerifyingKey::from_bytes(&bytes).map_err(|e| ProtocolError::BadKey(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Platform;

    fn manifest() -> Manifest {
        Manifest {
            release_id: "r1".into(),
            app_id: "demo".into(),
            channel: "production".into(),
            platform: Platform::Ios,
            entry: "main.lynx.bundle".into(),
            min_engine_version: "3.4".into(),
            native_fingerprint: "native-1".into(),
            archive_sha256: "0".repeat(64),
            archive_size: 10,
            created_at: 1,
        }
    }

    #[test]
    fn sign_and_verify_roundtrip() {
        let key = generate_signing_key();
        let mut keys = TrustedKeys::new();
        keys.insert("k1", key.verifying_key());
        let signed = SignedManifest::sign(&manifest(), "k1", &key).unwrap();
        assert_eq!(signed.verify(&keys).unwrap(), manifest());
    }

    #[test]
    fn rejects_tampered_payload() {
        let key = generate_signing_key();
        let mut keys = TrustedKeys::new();
        keys.insert("k1", key.verifying_key());
        let mut signed = SignedManifest::sign(&manifest(), "k1", &key).unwrap();
        signed.payload = signed.payload.replace("native-1", "native-2");
        assert!(matches!(
            signed.verify(&keys),
            Err(ProtocolError::BadSignature)
        ));
    }

    #[test]
    fn rejects_untrusted_key() {
        let key = generate_signing_key();
        let other = generate_signing_key();
        let mut keys = TrustedKeys::new();
        keys.insert("k1", other.verifying_key());
        let signed = SignedManifest::sign(&manifest(), "k1", &key).unwrap();
        assert!(matches!(
            signed.verify(&keys),
            Err(ProtocolError::BadSignature)
        ));
        let signed = SignedManifest::sign(&manifest(), "k2", &key).unwrap();
        assert!(matches!(
            signed.verify(&keys),
            Err(ProtocolError::UnknownKey(_))
        ));
    }

    #[test]
    fn key_encoding_roundtrip() {
        let key = generate_signing_key();
        let decoded = decode_signing_key(&encode_signing_key(&key)).unwrap();
        assert_eq!(decoded.to_bytes(), key.to_bytes());
        let list = format!(
            "a={},b={}",
            encode_public_key(&key.verifying_key()),
            encode_public_key(&key.verifying_key())
        );
        let keys = TrustedKeys::parse_list(&list).unwrap();
        assert!(keys.get("a").is_some() && keys.get("b").is_some());
    }
}
