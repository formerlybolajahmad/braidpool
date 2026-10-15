//! Spike: can a libp2p node use an identity derived from a 32-byte secp256k1 secret,
//! and is that identity linkable to a BIP340 x-only key?
//!
//! Subcommands
//!   info --secret-hex <64 hex>
//!   run  --secret-hex <64 hex> --listen <multiaddr> [--dial <multiaddr>]
//!        [--publish <text>] [--expect <text>] [--timeout <secs>] [--ed25519]
//!
//! Machine-readable lines start with `RESULT `; run.sh greps them.

use futures::StreamExt;
use libp2p::{
    floodsub::{self, Floodsub, FloodsubEvent},
    identify,
    identity::{self, KeyType},
    ping,
    swarm::{NetworkBehaviour, SwarmEvent},
    Multiaddr, SwarmBuilder,
};
use std::time::Duration;

#[derive(NetworkBehaviour)]
struct Behaviour {
    identify: identify::Behaviour,
    ping: ping::Behaviour,
    floodsub: Floodsub,
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn secret_from_hex(h: &str) -> [u8; 32] {
    let v = hex::decode(h).expect("secret must be hex");
    v.try_into().expect("secret must be 32 bytes")
}

/// The step Braidpool would take: 32-byte secret -> libp2p secp256k1 keypair.
fn libp2p_keypair(secret: [u8; 32]) -> identity::Keypair {
    let mut copy = secret; // try_from_bytes zeroizes its input, so give it a copy
    let sk = identity::secp256k1::SecretKey::try_from_bytes(&mut copy).expect("valid scalar");
    identity::secp256k1::Keypair::from(sk).into()
}

/// BIP340 x-only public key for the same secret, via the bitcoin-side library.
fn bip340_xonly(secret: [u8; 32]) -> [u8; 32] {
    let sk = secp256k1::SecretKey::from_slice(&secret).unwrap();
    let kp = secp256k1::Keypair::from_secret_key(secp256k1::SECP256K1, &sk);
    kp.x_only_public_key().0.serialize()
}

/// Extract the x coordinate from a libp2p secp256k1 public key (33-byte compressed).
fn xonly_of(pk: &identity::PublicKey) -> Option<[u8; 32]> {
    let k = pk.clone().try_into_secp256k1().ok()?;
    let c = k.to_bytes(); // 02/03 || x
    Some(c[1..33].try_into().unwrap())
}

fn info(secret: [u8; 32]) {
    let kp = libp2p_keypair(secret);
    let pk = kp.public();
    let peer_id = pk.to_peer_id();
    let comp = pk.clone().try_into_secp256k1().unwrap().to_bytes();
    let x = xonly_of(&pk).unwrap();
    println!("RESULT peer_id={peer_id}");
    println!("RESULT key_type={:?}", pk.key_type());
    println!("RESULT libp2p_pubkey_compressed={}", hex::encode(comp));
    println!("RESULT libp2p_x={}", hex::encode(x));
    println!("RESULT bip340_x={}", hex::encode(bip340_xonly(secret)));
    println!("RESULT x_matches_bip340={}", x == bip340_xonly(secret));
    // Is the key recoverable from the PeerId alone (identity multihash)?
    let mh = peer_id.to_bytes();
    println!("RESULT peer_id_multihash_len={}", mh.len());
    println!("RESULT peer_id_identity_multihash={}", mh[0] == 0x00);
    println!("RESULT peer_id_contains_pubkey={}", mh.windows(33).any(|w| w == comp));
}

async fn run(args: Vec<String>) {
    let kp = if args.iter().any(|a| a == "--ed25519") {
        identity::Keypair::generate_ed25519()
    } else {
        libp2p_keypair(secret_from_hex(&arg(&args, "--secret-hex").expect("--secret-hex")))
    };
    let local_peer = kp.public().to_peer_id();
    let listen: Multiaddr = arg(&args, "--listen").expect("--listen").parse().unwrap();
    let dial: Option<Multiaddr> = arg(&args, "--dial").map(|d| d.parse().unwrap());
    let publish = arg(&args, "--publish");
    let expect = arg(&args, "--expect");
    let timeout: u64 = arg(&args, "--timeout").map(|t| t.parse().unwrap()).unwrap_or(20);
    let topic = floodsub::Topic::new("spike");

    let mut swarm = SwarmBuilder::with_existing_identity(kp)
        .with_tokio()
        .with_quic()
        .with_behaviour(|k| Behaviour {
            identify: identify::Behaviour::new(identify::Config::new(
                "/braidpool-spike/1.0.0".to_string(),
                k.public(),
            )),
            ping: ping::Behaviour::new(ping::Config::default()),
            floodsub: Floodsub::from_config(floodsub::FloodsubConfig::new(local_peer)),
        })
        .unwrap()
        .with_swarm_config(|c| c.with_idle_connection_timeout(Duration::from_secs(60)))
        .build();

    swarm.behaviour_mut().floodsub.subscribe(topic.clone());
    swarm.listen_on(listen).unwrap();
    if let Some(d) = dial {
        swarm.dial(d).unwrap();
    }
    println!("RESULT local_peer_id={local_peer}");

    let deadline = tokio::time::sleep(Duration::from_secs(timeout));
    tokio::pin!(deadline);
    let mut published = false;
    let mut got_message = false;
    let mut identified = false;
    let mut pinged = false;
    let mut peer_subscribed = false;
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    let mut publish_count = 0u32;

    loop {
        tokio::select! {
            _ = &mut deadline => { println!("RESULT outcome=timeout"); break; }
            // Floodsub has no delivery guarantee at the instant a peer's subscription is seen
            // (outbound stream may not be open yet), so the publisher retries once a second.
            _ = tick.tick(), if peer_subscribed && publish.is_some() => {
                if let Some(p) = &publish {
                    swarm.behaviour_mut().floodsub.publish(topic.clone(), p.clone().into_bytes());
                    publish_count += 1;
                    if publish_count == 1 { println!("RESULT published={p}"); }
                    if publish_count >= 5 { published = true; }
                }
            }
            ev = swarm.select_next_some() => match ev {
                SwarmEvent::ConnectionEstablished { peer_id, endpoint, .. } => {
                    println!("RESULT connection_established peer={peer_id} dialer={}", endpoint.is_dialer());
                    swarm.behaviour_mut().floodsub.add_node_to_partial_view(peer_id);
                }
                SwarmEvent::Behaviour(BehaviourEvent::Identify(identify::Event::Received { peer_id, info, .. })) => {
                    let kt = info.public_key.key_type();
                    let id_ok = info.public_key.to_peer_id() == peer_id;
                    let x = xonly_of(&info.public_key).map(hex::encode).unwrap_or_else(|| "none".into());
                    println!("RESULT identify_received peer={peer_id} key_type={kt:?} peerid_matches_key={id_ok} x={x}");
                    if kt != KeyType::Secp256k1 { println!("RESULT policy_would_reject peer={peer_id} reason=non_secp256k1"); }
                    identified = true;
                }
                SwarmEvent::Behaviour(BehaviourEvent::Ping(ping::Event { result: Ok(rtt), peer, .. })) => {
                    if !pinged { println!("RESULT ping_ok peer={peer} rtt_ms={}", rtt.as_millis()); pinged = true; }
                }
                SwarmEvent::Behaviour(BehaviourEvent::Floodsub(FloodsubEvent::Subscribed { peer_id, .. })) => {
                    println!("RESULT floodsub_peer_subscribed peer={peer_id}");
                    peer_subscribed = true;
                }
                SwarmEvent::Behaviour(BehaviourEvent::Floodsub(FloodsubEvent::Message(m))) => {
                    let text = String::from_utf8_lossy(&m.data).to_string();
                    println!("RESULT floodsub_message from={} data={text}", m.source);
                    if expect.as_deref() == Some(text.as_str()) { got_message = true; }
                }
                SwarmEvent::OutgoingConnectionError { error, .. } => println!("RESULT outgoing_error={error}"),
                SwarmEvent::IncomingConnectionError { error, .. } => println!("RESULT incoming_error={error}"),
                _ => {}
            }
        }
        let done_publisher = publish.is_some() && published && identified && pinged; // 5 attempts sent
        let done_listener = expect.is_some() && got_message && identified;
        if done_publisher || done_listener {
            // linger briefly so the other side can finish
            tokio::time::sleep(Duration::from_secs(2)).await;
            println!("RESULT outcome=ok");
            break;
        }
    }
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("info") => info(secret_from_hex(&arg(&args, "--secret-hex").expect("--secret-hex"))),
        Some("run") => run(args).await,
        _ => eprintln!("usage: info|run (see source header)"),
    }
}
