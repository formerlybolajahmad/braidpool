use bitcoin::{
    secp256k1::{Keypair, Message, Secp256k1, SecretKey},
    XOnlyPublicKey,
};
use rand::{rngs::OsRng, RngCore};
use std::{
    fmt,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};
use tracing::info;

use zeroize::Zeroizing;

use crate::{
    bead::{sign::uncommitted_sighash, Bead},
    error::BeadSignError,
    miner_identity::key_file::read_or_create_secret,
};

mod core_dumps;
mod key_file;

pub use core_dumps::disable_core_dumps;

pub const MINER_SECP256K1_FILENAME: &str = "miner_secp256k1.key";
fn miner_key_path(datadir: &Path) -> PathBuf {
    datadir.join(MINER_SECP256K1_FILENAME)
}

/// The miner's secp256k1 key, used to sign beads.
///
/// The secret cannot be read through this type: it only exposes [`MinerIdentity::pubkey`] and
/// [`MinerIdentity::sign_bead`]. It is not `Clone`, so share one instance through an `Arc`.
/// The secret is erased on drop, on a best-effort basis (see [`Keypair::non_secure_erase`]).
///
/// This guards against misuse of the API, not against code in the same process: anything
/// that can read this process's memory can read the key.
pub struct MinerIdentity(Keypair);

impl Drop for MinerIdentity {
    fn drop(&mut self) {
        self.0.non_secure_erase();
    }
}

impl fmt::Debug for MinerIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MinerIdentity")
            .field("pubkey", &self.pubkey())
            .finish_non_exhaustive()
    }
}

impl MinerIdentity {
    /// Build an identity from `secret`. The local copy of `secret` is erased afterwards.
    pub fn from_secret(mut secret: SecretKey) -> Self {
        let keypair = Keypair::from_secret_key(&Secp256k1::signing_only(), &secret);
        secret.non_secure_erase();
        Self(keypair)
    }

    pub fn generate() -> Self {
        Self::from_secret(SecretKey::new(&mut OsRng))
    }

    pub fn load_or_generate(datadir: impl AsRef<Path>) -> io::Result<Self> {
        let path = miner_key_path(datadir.as_ref());
        let (bytes, created) = read_or_create_secret(&path, || {
            Ok(Zeroizing::new(Self::generate().0.secret_bytes()))
        })?;
        let mut secret = SecretKey::from_slice(&bytes[..]).map_err(|e| {
            io::Error::new(
                ErrorKind::InvalidData,
                format!("invalid miner secp256k1 secret at {}: {e}", path.display()),
            )
        })?;
        if created {
            info!(path = %path.display(), "Generated miner secp256k1 identity");
        } else {
            info!(path = %path.display(), "Loaded miner secp256k1 identity");
        }
        let identity = Self::from_secret(secret);
        secret.non_secure_erase();
        Ok(identity)
    }

    pub fn pubkey(&self) -> XOnlyPublicKey {
        self.0.x_only_public_key().0
    }

    /// Set `comm_pub_key` to this identity, then sign. Call after every other field is final.
    pub fn sign_bead(&self, bead: &mut Bead) -> Result<(), BeadSignError> {
        let mut aux_rand = [0u8; 32];
        OsRng
            .try_fill_bytes(&mut aux_rand)
            .map_err(|e| BeadSignError::Randomness(e.to_string()))?;
        self.sign_bead_with_aux_rand(bead, &aux_rand)
    }

    fn sign_bead_with_aux_rand(
        &self,
        bead: &mut Bead,
        aux_rand: &[u8; 32],
    ) -> Result<(), BeadSignError> {
        bead.committed_metadata.comm_pub_key = self.pubkey();
        let msg = Message::from_digest(uncommitted_sighash(bead)?);
        bead.uncommitted_metadata.signature =
            Secp256k1::signing_only().sign_schnorr_with_aux_rand(&msg, &self.0, aux_rand);
        Ok(())
    }

    /// Deterministic identity for tests that need a shared `comm_pub_key`.
    #[cfg(test)]
    pub fn test_fixture() -> Self {
        let mut bytes = [0u8; 32];
        bytes[31] = 1;
        Self::from_secret(
            SecretKey::from_slice(&bytes).expect("integer 1 is a valid secp256k1 secret"),
        )
    }
}

#[cfg(test)]
mod tests;
