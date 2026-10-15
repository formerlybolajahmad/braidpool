//! BIP340 Schnorr signatures over uncommitted bead metadata.
//!
//! The signed message is a tagged hash (`Braidpool/bead/uncommitted/v1`) of the
//! uncommitted fields plus the block header and committed metadata, so a valid
//! signature cannot be transplanted onto a different bead.

use crate::bead::Bead;
use crate::braid::{AddBeadStatus, Braid};
use bitcoin::consensus::encode::Encodable;
use bitcoin::hashes::{sha256, Hash, HashEngine};
use bitcoin::secp256k1::schnorr::Signature as SchnorrSignature;
use bitcoin::secp256k1::{Message, Secp256k1, SecretKey};
use bitcoin::XOnlyPublicKey;
use std::fmt;

/// Domain-separation tag for uncommitted-metadata Schnorr signatures.
/// REVIEW: Schnorr requires a unique tag for different message types, but we use the same tag for all beads.
pub const UNCOMMITTED_SIGHASH_TAG: &[u8] = b"Braidpool/bead/uncommitted/v1";

/// Errors while signing or verifying a bead's uncommitted Schnorr signature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BeadSignError {
    /// Consensus encoding of signed fields failed.
    Encode(String),
    /// The Schnorr signature does not match `comm_pub_key`.
    InvalidSignature,
    /// `comm_pub_key` is on the key denylist (its secret is publicly known).
    DeniedKey,
}

impl fmt::Display for BeadSignError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BeadSignError::Encode(e) => write!(f, "failed to encode bead sighash payload: {e}"),
            BeadSignError::InvalidSignature => {
                write!(f, "invalid Schnorr signature on uncommitted metadata")
            }
            BeadSignError::DeniedKey => write!(f, "miner key is on the key denylist"),
        }
    }
}

impl std::error::Error for BeadSignError {}

/// BIP340 tagged hash: SHA256(SHA256(tag) || SHA256(tag) || msg).
pub fn tagged_hash(tag: &[u8], msg: &[u8]) -> [u8; 32] {
    let tag_hash = sha256::Hash::hash(tag);
    let mut engine = sha256::Hash::engine();
    engine.input(tag_hash.as_byte_array());
    engine.input(tag_hash.as_byte_array());
    engine.input(msg);
    sha256::Hash::from_engine(engine).to_byte_array()
}

/// Consensus payload covered by the uncommitted Schnorr signature.
pub fn uncommitted_sighash_payload(bead: &Bead) -> Result<Vec<u8>, BeadSignError> {
    let mut payload = Vec::new();
    bead.uncommitted_metadata
        .extra_nonce_1
        .consensus_encode(&mut payload)
        .map_err(|e| BeadSignError::Encode(e.to_string()))?;
    bead.uncommitted_metadata
        .extra_nonce_2
        .consensus_encode(&mut payload)
        .map_err(|e| BeadSignError::Encode(e.to_string()))?;
    bead.uncommitted_metadata
        .broadcast_timestamp
        .to_consensus_u32()
        .consensus_encode(&mut payload)
        .map_err(|e| BeadSignError::Encode(e.to_string()))?;
    bead.block_header
        .consensus_encode(&mut payload)
        .map_err(|e| BeadSignError::Encode(e.to_string()))?;
    bead.committed_metadata
        .consensus_encode(&mut payload)
        .map_err(|e| BeadSignError::Encode(e.to_string()))?;
    Ok(payload)
}

/// Digest passed to BIP340 sign/verify.
pub fn uncommitted_sighash(bead: &Bead) -> Result<[u8; 32], BeadSignError> {
    Ok(tagged_hash(
        UNCOMMITTED_SIGHASH_TAG,
        &uncommitted_sighash_payload(bead)?,
    ))
}

/// Sign `bead.uncommitted_metadata` with `secret`. Does not change `comm_pub_key`.
pub fn sign_uncommitted_metadata(bead: &mut Bead, secret: &SecretKey) -> Result<(), BeadSignError> {
    let digest = uncommitted_sighash(bead)?;
    let secp = Secp256k1::signing_only();
    let keypair = bitcoin::secp256k1::Keypair::from_secret_key(&secp, secret);
    let msg = Message::from_digest(digest);
    bead.uncommitted_metadata.signature = secp.sign_schnorr_no_aux_rand(&msg, &keypair);
    Ok(())
}

/// Verify `bead.uncommitted_metadata.signature` against `comm_pub_key`.
pub fn verify_uncommitted_signature(bead: &Bead) -> Result<(), BeadSignError> {
    let digest = uncommitted_sighash(bead)?;
    let secp = Secp256k1::verification_only();
    let msg = Message::from_digest(digest);
    secp.verify_schnorr(
        &bead.uncommitted_metadata.signature,
        &msg,
        &bead.committed_metadata.comm_pub_key,
    )
    .map_err(|_| BeadSignError::InvalidSignature)
}

/// A bead that has been checked: its Schnorr signature is valid under its own `comm_pub_key`,
/// and that key is not on the denylist.
///
/// It borrows the bead, so holding one costs nothing. [`Braid::extend_verified`] accepts only this
/// type and [`Braid::extend`] is not public, so outside this crate a bead cannot reach the DAG
/// without passing through [`VerifiedBead::new`].
#[derive(Debug, Clone, Copy)]
pub struct VerifiedBead<'a>(&'a Bead);

impl<'a> VerifiedBead<'a> {
    /// Check `bead` against the process-wide key denylist.
    ///
    /// # Errors
    /// [`BeadSignError::DeniedKey`] or [`BeadSignError::InvalidSignature`].
    pub fn new(bead: &'a Bead) -> Result<Self, BeadSignError> {
        Self::with_denylist(bead, crate::miner_identity::active_key_denylist())
    }

    /// [`VerifiedBead::new`] with an explicit denylist.
    pub fn with_denylist(
        bead: &'a Bead,
        denylist: &crate::miner_identity::KeyDenylist,
    ) -> Result<Self, BeadSignError> {
        if denylist.contains(&bead.committed_metadata.comm_pub_key) {
            return Err(BeadSignError::DeniedKey);
        }
        verify_uncommitted_signature(bead)?;
        Ok(Self(bead))
    }

    /// The verified bead.
    pub fn bead(&self) -> &'a Bead {
        self.0
    }
}

/// Reject beads whose uncommitted Schnorr signature is invalid or whose miner key is on the
/// process-wide denylist, then extend the DAG.
pub fn extend_verified(braid: &mut Braid, bead: &Bead) -> AddBeadStatus {
    extend_verified_with(braid, bead, crate::miner_identity::active_key_denylist())
}

/// [`extend_verified`] with an explicit denylist.
pub fn extend_verified_with(
    braid: &mut Braid,
    bead: &Bead,
    denylist: &crate::miner_identity::KeyDenylist,
) -> AddBeadStatus {
    match VerifiedBead::with_denylist(bead, denylist) {
        Ok(verified) => braid.extend_verified(verified),
        Err(_) => AddBeadStatus::InvalidBead,
    }
}

/// Parse a committed miner pubkey: must be exactly 32 valid x-only bytes.
pub fn parse_xonly_pubkey(bytes: &[u8]) -> Result<XOnlyPublicKey, String> {
    if bytes.len() != 32 {
        return Err(format!(
            "comm_pub_key must be 32 bytes (x-only), got {}",
            bytes.len()
        ));
    }
    XOnlyPublicKey::from_slice(bytes).map_err(|e| format!("invalid x-only comm_pub_key: {e}"))
}

/// Parse a BIP340 Schnorr signature: must be exactly 64 bytes.
pub fn parse_schnorr_signature(bytes: &[u8]) -> Result<SchnorrSignature, String> {
    SchnorrSignature::from_slice(bytes)
        .map_err(|e| format!("invalid Schnorr signature ({} bytes): {e}", bytes.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::miner_identity::{KeyDenylist, MinerIdentity};
    use crate::utils::create_test_bead;
    use bitcoin::consensus::{deserialize, serialize};

    #[test]
    fn sign_verify_roundtrip() {
        let identity = MinerIdentity::generate();
        let mut bead = create_test_bead(1, None);
        bead.committed_metadata.comm_pub_key = identity.xonly();
        sign_uncommitted_metadata(&mut bead, identity.secret_for_tests()).unwrap();
        verify_uncommitted_signature(&bead).unwrap();
    }

    #[test]
    fn rejects_wrong_signer() {
        let signer = MinerIdentity::generate();
        let other = MinerIdentity::generate();
        let mut bead = create_test_bead(1, None);
        bead.committed_metadata.comm_pub_key = other.xonly();
        sign_uncommitted_metadata(&mut bead, signer.secret_for_tests()).unwrap();
        assert_eq!(
            verify_uncommitted_signature(&bead),
            Err(BeadSignError::InvalidSignature)
        );
    }

    #[test]
    fn rejects_transplanted_signature() {
        let identity = MinerIdentity::generate();
        let mut bead_a = create_test_bead(1, None);
        bead_a.committed_metadata.comm_pub_key = identity.xonly();
        sign_uncommitted_metadata(&mut bead_a, identity.secret_for_tests()).unwrap();

        let mut bead_b = create_test_bead(2, None);
        bead_b.committed_metadata.comm_pub_key = identity.xonly();
        bead_b.uncommitted_metadata.signature = bead_a.uncommitted_metadata.signature;
        assert_eq!(
            verify_uncommitted_signature(&bead_b),
            Err(BeadSignError::InvalidSignature)
        );
    }

    #[test]
    fn parse_xonly_rejects_compressed_pubkey() {
        let compressed =
            hex::decode("020202020202020202020202020202020202020202020202020202020202020202")
                .unwrap();
        assert!(parse_xonly_pubkey(&compressed).is_err());
    }

    #[test]
    fn parse_schnorr_rejects_der() {
        let der = hex::decode(
            "3046022100839c1fbc5304de944f697c9f4b1d01d1faeba32d751c0f7acb21ac8a0f436a72022100e89bd46bb3a5a62adc679f659b7ce876d83ee297c7a5587b2011c4fcc72eab45",
        )
        .unwrap();
        assert!(parse_schnorr_signature(&der).is_err());
    }

    #[test]
    fn extend_verified_rejects_unsigned() {
        let mut braid = crate::braid::Braid::new(Vec::new(), crate::config::PoolNetwork::Cpunet);
        let bead = create_test_bead(1, None);
        let mut unsigned = bead.clone();
        unsigned.uncommitted_metadata.signature = SchnorrSignature::from_slice(&[0u8; 64]).unwrap();
        assert!(matches!(
            extend_verified(&mut braid, &unsigned),
            AddBeadStatus::InvalidBead
        ));
        assert!(matches!(
            extend_verified(&mut braid, &bead),
            AddBeadStatus::BeadAdded { .. }
        ));
    }

    #[test]
    fn consensus_roundtrip_xonly_and_schnorr() {
        let identity = MinerIdentity::generate();
        let mut bead = create_test_bead(1, None);
        bead.committed_metadata.comm_pub_key = identity.xonly();
        sign_uncommitted_metadata(&mut bead, identity.secret_for_tests()).unwrap();
        let bytes = serialize(&bead);
        let decoded: Bead = deserialize(&bytes).unwrap();
        assert_eq!(decoded, bead);
        verify_uncommitted_signature(&decoded).unwrap();
    }

    #[test]
    fn extend_verified_with_rejects_a_denied_key_even_with_a_valid_signature() {
        use crate::miner_identity::KeyDenylist;
        let mut braid = crate::braid::Braid::new(Vec::new(), crate::config::PoolNetwork::Cpunet);
        let mut bead = create_test_bead(1, None);
        let known = MinerIdentity::test_fixture(); // secret 1, publicly known
        known.sign_bead(&mut bead).unwrap();
        verify_uncommitted_signature(&bead).unwrap(); // the signature itself is valid
        assert!(matches!(
            extend_verified_with(&mut braid, &bead, &KeyDenylist::known_secrets()),
            AddBeadStatus::InvalidBead
        ));
        assert!(braid.beads.is_empty());
        // The same bead is accepted when nothing is denied.
        assert!(matches!(
            extend_verified_with(&mut braid, &bead, &KeyDenylist::empty()),
            AddBeadStatus::BeadAdded { .. }
        ));
    }

    #[test]
    fn extend_verified_with_accepts_an_ordinary_key() {
        use crate::miner_identity::KeyDenylist;
        let mut braid = crate::braid::Braid::new(Vec::new(), crate::config::PoolNetwork::Cpunet);
        let mut bead = create_test_bead(1, None);
        MinerIdentity::generate().sign_bead(&mut bead).unwrap();
        assert!(matches!(
            extend_verified_with(&mut braid, &bead, &KeyDenylist::known_secrets()),
            AddBeadStatus::BeadAdded { .. }
        ));
    }

    fn signed_bead(index: u32) -> Bead {
        let identity = MinerIdentity::generate();
        let mut bead = create_test_bead(index, None);
        identity.sign_bead(&mut bead).unwrap();
        bead
    }

    #[test]
    fn verified_bead_accepts_a_correctly_signed_bead() {
        let bead = signed_bead(1);
        let verified = VerifiedBead::with_denylist(&bead, &KeyDenylist::empty()).unwrap();
        assert_eq!(verified.bead(), &bead);
    }

    #[test]
    fn verified_bead_rejects_a_bead_changed_after_signing() {
        let mut bead = signed_bead(1);
        bead.block_header.nonce ^= 1;
        assert_eq!(
            VerifiedBead::with_denylist(&bead, &KeyDenylist::empty()).unwrap_err(),
            BeadSignError::InvalidSignature
        );
    }

    #[test]
    fn verified_bead_rejects_a_denied_key_even_with_a_valid_signature() {
        let bead = signed_bead(1);
        let denylist = KeyDenylist::empty().with_key(bead.committed_metadata.comm_pub_key);
        assert_eq!(
            VerifiedBead::with_denylist(&bead, &denylist).unwrap_err(),
            BeadSignError::DeniedKey
        );
        // the same bead is fine when its key is not denied
        assert!(VerifiedBead::with_denylist(&bead, &KeyDenylist::empty()).is_ok());
    }

    #[test]
    fn braid_extend_verified_takes_only_a_verified_bead() {
        let mut braid = Braid::new(Vec::new(), crate::config::PoolNetwork::Cpunet);
        let bead = signed_bead(1);
        let verified = VerifiedBead::with_denylist(&bead, &KeyDenylist::empty()).unwrap();
        assert!(matches!(
            braid.extend_verified(verified),
            AddBeadStatus::BeadAdded { .. }
        ));
    }

    #[test]
    fn a_bead_left_with_the_placeholder_key_never_verifies() {
        // `CommittedMetadata::default()` carries a key nobody holds the secret for. Even a bead
        // signed by someone else's secret, without `sign_bead` swapping the key in, fails.
        let identity = MinerIdentity::generate();
        let mut bead = create_test_bead(1, None);
        bead.committed_metadata = crate::committed_metadata::CommittedMetadata::default();
        sign_uncommitted_metadata(&mut bead, identity.secret_for_tests()).unwrap();
        assert_eq!(
            verify_uncommitted_signature(&bead),
            Err(BeadSignError::InvalidSignature)
        );
        assert!(VerifiedBead::with_denylist(&bead, &KeyDenylist::empty()).is_err());
    }
}
