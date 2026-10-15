#!/usr/bin/env bash
# Replicates the Phase 1 spike. Run from this directory:  ./run.sh
set -u
cd "$(dirname "$0")"
OUT=${OUT:-./out}; rm -rf "$OUT"; mkdir -p "$OUT"
# Fixed, publicly-known TEST secrets. Never use these for real keys.
S1=0000000000000000000000000000000000000000000000000000000000000001
S2=1111111111111111111111111111111111111111111111111111111111111111
S3=00000000000000000000000000000000000000000000000000000000000000ff
BIN=./target/debug/libp2p-secp256k1-spike
cargo build --quiet || exit 1
pass=0; fail=0
check() { if [ "$2" = "1" ]; then echo "PASS  $1"; pass=$((pass+1)); else echo "FAIL  $1"; fail=$((fail+1)); fi; }
has() { grep -q "$2" "$1" && echo 1 || echo 0; }

# T1: derivation, PeerId shape, x-only linkage, determinism
$BIN info --secret-hex $S2 > $OUT/info_a.txt
$BIN info --secret-hex $S2 > $OUT/info_b.txt
$BIN info --secret-hex $S3 > $OUT/info_c.txt
$BIN info --secret-hex $S1 > $OUT/info_g.txt
check "T1a key_type is Secp256k1"                 "$(has $OUT/info_a.txt 'key_type=Secp256k1')"
check "T1b libp2p x == BIP340 x-only (same secret)" "$(has $OUT/info_a.txt 'x_matches_bip340=true')"
check "T1c PeerId is an identity multihash embedding the key" "$(( $(has $OUT/info_a.txt 'peer_id_identity_multihash=true') & $(has $OUT/info_a.txt 'peer_id_contains_pubkey=true') ))"
check "T1d same secret -> same PeerId (restart stable)" "$([ "$(grep 'RESULT peer_id=' $OUT/info_a.txt)" = "$(grep 'RESULT peer_id=' $OUT/info_b.txt)" ] && echo 1 || echo 0)"
check "T1e different secret -> different PeerId"  "$([ "$(grep 'RESULT peer_id=' $OUT/info_a.txt)" != "$(grep 'RESULT peer_id=' $OUT/info_c.txt)" ] && echo 1 || echo 0)"
check "T1f x-only for secret=1 is the generator G x" "$(has $OUT/info_g.txt 'libp2p_x=79be667ef9dcbbac55a06295ce870b07029bfcdb2dce28d959f2815b16f81798')"

# T2: two secp256k1 nodes over QUIC: connect, identify, ping, floodsub delivery
$BIN run --secret-hex $S1 --listen /ip4/127.0.0.1/udp/47001/quic-v1 --expect hello-from-B --timeout 25 > $OUT/node_a.txt 2>&1 &
APID=$!; sleep 1
$BIN run --secret-hex $S2 --listen /ip4/127.0.0.1/udp/47002/quic-v1 --dial /ip4/127.0.0.1/udp/47001/quic-v1 --publish hello-from-B --timeout 25 > $OUT/node_b.txt 2>&1
wait $APID
check "T2a QUIC connection established"           "$(has $OUT/node_b.txt 'connection_established')"
check "T2b identify delivers a secp256k1 key whose PeerId matches" "$(has $OUT/node_a.txt 'key_type=Secp256k1 peerid_matches_key=true')"
check "T2c ping succeeds"                         "$(has $OUT/node_b.txt 'ping_ok')"
check "T2d floodsub message delivered A<-B"       "$(has $OUT/node_a.txt 'floodsub_message.*data=hello-from-B')"
check "T2e identify x seen by A equals B's BIP340 x" "$(grep -q "x=$(grep -o 'bip340_x=.*' $OUT/info_a.txt | cut -d= -f2)" $OUT/node_a.txt && echo 1 || echo 0)"
check "T2f both nodes exit ok"                    "$(( $(has $OUT/node_a.txt 'outcome=ok') & $(has $OUT/node_b.txt 'outcome=ok') ))"

# T3: mixed network: ed25519 peer dials a secp256k1 node. Transport allows it; policy must reject.
$BIN run --secret-hex $S1 --listen /ip4/127.0.0.1/udp/47003/quic-v1 --timeout 10 > $OUT/node_s.txt 2>&1 &
SPID=$!; sleep 1
$BIN run --ed25519 --listen /ip4/127.0.0.1/udp/47004/quic-v1 --dial /ip4/127.0.0.1/udp/47003/quic-v1 --timeout 10 > $OUT/node_e.txt 2>&1
wait $SPID
check "T3a libp2p itself accepts the ed25519 peer (so enforcement must be app-level)" "$(has $OUT/node_s.txt 'connection_established')"
check "T3b identify exposes Ed25519 so a policy check can reject it" "$(has $OUT/node_s.txt 'policy_would_reject.*non_secp256k1')"

# T4 (control): the same harness with two ed25519 nodes, to show T2 results are not key-type specific
$BIN run --ed25519 --listen /ip4/127.0.0.1/udp/47011/quic-v1 --expect hello-from-B --timeout 25 > $OUT/ctl_a.txt 2>&1 &
CPID=$!; sleep 1
$BIN run --ed25519 --listen /ip4/127.0.0.1/udp/47012/quic-v1 --dial /ip4/127.0.0.1/udp/47011/quic-v1 --publish hello-from-B --timeout 25 > $OUT/ctl_b.txt 2>&1
wait $CPID
check "T4  control: ed25519<->ed25519 floodsub delivery behaves the same" "$(has $OUT/ctl_a.txt 'floodsub_message.*data=hello-from-B')"

echo; echo "passed=$pass failed=$fail   (logs in $OUT/)"
[ $fail -eq 0 ]
