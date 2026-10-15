# Phase 1 spike: libp2p identity derived from the miner's secp256k1 secret

Status: **complete, 15/15 checks pass** (macOS arm64, first run 2026-10-12, re-verified 2026-10-15 after the sources were restored).
Scope: a throwaway experiment. It shares no code with `node/` and is not part of the cargo workspace.

## Why this spike exists

Braidpool currently has two unrelated secrets per node (see `docs/identity_specifications.md`):

| Secret | Algorithm | Used for |
|---|---|---|
| `datadir/miner_secp256k1` | secp256k1 | `CommittedMetadata.comm_pub_key` and bead signatures (BIP340 Schnorr) |
| `datadir/keystore` | ed25519 (random, libp2p protobuf) | PeerId, QUIC/TLS handshake, identify, Kademlia, floodsub |

"Option 2" of the identity plan replaces the second secret: build the libp2p keypair
from the **same 32-byte secret** as the miner key, so that one key is both the PeerId
and the bead signer's key. Before changing the node we need to know whether that is even
workable on the libp2p version Braidpool uses. This spike answers that, and only that.

Questions asked:

1. Can a libp2p `Keypair` be built from a 32-byte secp256k1 secret, and is it stable across restarts?
2. Is the libp2p public key linkable to the BIP340 x-only key derived from the same secret?
3. Can the PeerId alone reveal that key (so peers can link a PeerId to a bead's `comm_pub_key`)?
4. Does the stack Braidpool uses (QUIC + identify + ping + floodsub) work with such an identity?
5. Does libp2p itself keep ed25519 peers out? (If not, "secp256k1 only" must be enforced by Braidpool.)

## Result

| Q | Finding | Evidence |
|---|---|---|
| 1 | Yes. `secp256k1::SecretKey::try_from_bytes` then `Keypair::from(...)` gives a stable identity. Same secret gives the same PeerId; different secrets differ | T1a, T1d, T1e |
| 2 | Yes. The x-coordinate of libp2p's 33-byte compressed key equals the BIP340 x-only key computed by the `secp256k1` crate. The parity byte (`02`/`03`) is simply dropped; the secret `0x11…11` has an odd-y key (`03…`) and still matches | T1b, T2e |
| 3 | Yes. The PeerId is an identity multihash (39 bytes) that contains the compressed key in plaintext, so the x-only key can be read straight out of a PeerId | T1c |
| 4 | Yes. Two secp256k1 nodes connect over QUIC, identify each other (key type, PeerId-matches-key), ping, and exchange a floodsub message | T2a to T2f |
| 5 | **No.** libp2p accepts an ed25519 peer on a secp256k1 node. Identify exposes the peer's key type, so Braidpool can reject it, but it has to do so itself | T3a, T3b |

Verdict: **Option 2 is viable on this stack. Proceed to Phase 2.**

## What this does and does not prove

Proven: items above, for the dependency versions below, on one machine.

Not proven (carry into later phases):

- It uses a toy behaviour (identify, ping, floodsub), not Braidpool's full behaviour: no Kademlia,
  no `bead-sync` request-response codec, no bootnode/DNS dialing. Phase 3 should re-run the checks inside the real node.
- Linux and Docker were not tested.
- It does not settle the **cryptographic** question of using one secret under ECDSA (libp2p signs with
  ECDSA/SHA-256/DER) and BIP340 Schnorr. See the "Key reuse across schemes" section of `docs/identity_specifications.md`.
- libp2p's transport authentication stays ECDSA. This spike does not make the transport Schnorr; it makes the identity single-rooted.
- Behaviour with the same secret on two machines (PeerId collision) was not exercised.

## Things learned along the way

1. **The first run had 2 failures (floodsub delivery), and they were a harness bug, not a secp256k1 problem.**
   The publisher sent exactly once, in the same event that reported the peer's subscription, and the
   message was lost. To tell the difference the same harness was run with two ed25519 nodes; it failed
   identically (control, T4). The fix was to retry publishing once a second for five attempts. After that, all checks pass for both key types.
   Practical note for functional tests: tests that rely on floodsub should wait or retry, not publish once on "peer subscribed".
2. **Do not hand `try_from_bytes` your only copy of the secret.** It zeroizes its input on success. The spike passes a copy; the node should do the same.
3. A `Broken pipe` panic message in an earlier version came from piping `info` output into `grep -q`; cosmetic, removed by writing to a file first.
4. **Provenance note.** The sources of this spike were lost from the working tree on 2026-10-15 (consistent with a `git clean -fd`
   run on the repository, which deletes untracked files) and were rebuilt from the session transcript, then re-verified with `run.sh`.
   Keep spikes on a committed branch.

## Versions

```
rustc 1.98.0, cargo 1.98.0, Darwin arm64
libp2p 0.55.0, libp2p-identity 0.2.13, libp2p-quic 0.12.0, libp2p-tls 0.6.2,
libp2p-floodsub 0.46.0, libp2p-identify 0.46.0, k256 0.13.4, secp256k1 0.29.1
```

`Cargo.lock` here was copied from the repository root so dependency versions match the node.
The libp2p `secp256k1` feature is enabled in this crate. It is **not** enabled in the node's workspace today (no `k256` in the repo's `Cargo.lock`).

## How to replicate

Prerequisites: a Rust toolchain; UDP ports 47001 to 47004 and 47011 to 47012 free on `127.0.0.1`. The first build compiles libp2p and takes a few minutes.

```bash
cd docs/spikes/libp2p-secp256k1
./run.sh
```

Expected tail:

```
PASS  T4  control: ed25519<->ed25519 floodsub delivery behaves the same

passed=15 failed=0   (logs in ./out/)
```

Per-node logs are written to `out/` (gitignored). Every observation is a `RESULT key=value` line.

Manual probes:

```bash
# Show the identity derived from a secret (test secret, never use for real keys)
./target/debug/libp2p-secp256k1-spike info \
  --secret-hex 1111111111111111111111111111111111111111111111111111111111111111

# Two nodes by hand (separate terminals)
./target/debug/libp2p-secp256k1-spike run \
  --secret-hex 0000000000000000000000000000000000000000000000000000000000000001 \
  --listen /ip4/127.0.0.1/udp/47001/quic-v1 --expect hi
./target/debug/libp2p-secp256k1-spike run \
  --secret-hex 1111111111111111111111111111111111111111111111111111111111111111 \
  --listen /ip4/127.0.0.1/udp/47002/quic-v1 --dial /ip4/127.0.0.1/udp/47001/quic-v1 --publish hi
```

## Checks

| ID | Checks that |
|---|---|
| T1a | `Keypair` from the secret reports `Secp256k1` |
| T1b | libp2p x equals the BIP340 x-only key from the `secp256k1` crate |
| T1c | PeerId is an identity multihash embedding the compressed key |
| T1d | Same secret gives the same PeerId |
| T1e | Different secrets give different PeerIds |
| T1f | Secret `1` gives the generator point's x (sanity anchor) |
| T2a | QUIC connection established |
| T2b | Identify delivers a secp256k1 key whose derived PeerId matches the connection |
| T2c | Ping succeeds |
| T2d | Floodsub message delivered |
| T2e | The x-only key seen through identify equals the sender's BIP340 key |
| T2f | Both nodes finish `ok` |
| T3a | libp2p accepts an ed25519 peer on a secp256k1 node |
| T3b | Identify exposes `Ed25519`, so an application policy can reject it |
| T4 | Control: the same harness with two ed25519 nodes delivers a floodsub message |

## Files

- `src/main.rs`: the spike (`info` and `run` subcommands).
- `run.sh`: builds, runs every check, prints PASS/FAIL.
- `Cargo.toml`, `Cargo.lock`: standalone crate (empty `[workspace]`), lockfile copied from the repo.
- `.gitignore`: ignores `target/` and `out/`.

All secrets used are fixed public test values. Do not reuse them.

## Hand-off to Phase 2 and 3

- Derivation to use in the node: copy the 32-byte secret, `identity::secp256k1::SecretKey::try_from_bytes(&mut copy)`, `Keypair::from(sk).into()`.
- Linking helper to add: take `PublicKey::try_into_secp256k1().to_bytes()[1..33]` and compare with `comm_pub_key.serialize()`.
- Enforcement hook: in the identify `Received` handler, reject peers whose `info.public_key.key_type()` is not `Secp256k1` or whose `to_peer_id()` differs from the connection's PeerId (both are observable, see T2b and T3b).
