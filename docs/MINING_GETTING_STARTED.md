# Getting Started: Run Braidpool Without a Miner

You do not need an ASIC, a mining farm, or prior mining experience to start
here. Braidpool is still pre-launch. "Running as a miner" today means one of
three things, in this order:

| Path | What you get | What you need |
|------|----------------|---------------|
| **1. Explore the braid** | See beads, cohorts, and the Highest Work Path. Run the tests the project actually uses. | Python 3.8+ (and optionally Node.js for the dashboard) |
| **2. Mine on your laptop** | A local Braidpool node plus a CPU miner that finds shares over Stratum. | Rust, Cap'n Proto, a CPUNet Bitcoin node, and [`rust_cpunet_miner`](https://github.com/braidpool/rust_cpunet_miner) |
| **3. Point real hardware** | Device-latency measurements for the v0.1 data-gathering phase. | Path 2 working, plus one ASIC. Not required to contribute. |

If your goal is to contribute **FROST**, start on Path 1. FROST is specified and
still unimplemented. You will understand the DAG, payout story, and signer
placeholders long before you touch threshold signatures.

---

## What Braidpool is (in miner terms)

A normal mining pool is a company. You point hardware at their Stratum server.
They choose the block template, count your shares, and pay you.

Braidpool is a **decentralized pool**:

1. You run a **Bitcoin full node** and a **Braidpool node**.
2. Your Braidpool node builds its own block templates (like p2pool).
3. Your miner talks Stratum to *your* node (`localhost:3333` by default).
4. Shares are not just accounting tickets. Each valid share is a **bead** in a
   DAG. Beads can have multiple parents.
5. Beads that arrive close together form a **cohort**. The heaviest path through
   the DAG is the **Highest Work Path (HWP)**.
6. Over a Bitcoin difficulty epoch (~2 weeks) miners are paid **Full
   Proportional** to the work in their beads. Custody of those rewards is
   specified as a large **FROST** threshold signature. That signing path is
   not in the node yet.

CPUNet is the intended test network. It is a Bitcoin Core fork whose proof of
work appends `cpunet\0` before the double SHA-256. Regular `cpuminer` and
mainnet ASICs **cannot** mine CPUNet. Use `rust_cpunet_miner` for CPUNet.
Use `cpuminer` (`sha256d`) only on mainnet / testnet4 / signet.

---

## Path 1 — Explore without Bitcoin or hardware

This is the project's real "interact with features" loop for people who do not
yet run a node. Consensus math lives in Python first. The Rust node reimplements
it. The dashboard visualizes a live simulated braid over a WebSocket.

### 1. Clone and use `dev`

```sh
git clone https://github.com/braidpool/braidpool.git
cd braidpool
git checkout dev
```

Work from `dev`, not `main`. `main` is stale relative to the node and dashboard.

### 2. Python environment

The docs mention `tests/requirements.txt`. Those pins (`matplotlib==3.10.1`,
`numpy==2.2.4`, `scipy==1.15.2`) do **not** have wheels for Python 3.14, and
building them from source needs a working C compiler / accepted Xcode license
on macOS.

On Python 3.11–3.13 the pins usually install. On 3.14, install compatible
wheels instead:

```sh
cd tests
python3 -m venv venv
source venv/bin/activate   # Windows: venv\Scripts\activate
pip install bidict pytest websockets numpy scipy matplotlib
```

### 3. Run the consensus tests (this is the first feature you can "use")

```sh
cd tests
source venv/bin/activate
python -m pytest test_braid.py test_braid_parametrized.py -q
```

You should see on the order of **550+ tests** pass in a couple of seconds.
Those tests load 33 DAG fixtures from `tests/braids/` and check:

- `geneses()` / `tips()` — start and end of the DAG
- `cohorts()` — the horizontal slices used for ordering and payouts
- `highest_work_path()` — the heaviest chain through the DAG
- ancestor / descendant work, sub-braids, layout

This is how Braidpool tests consensus **without mining**.

### 4. Poke a braid yourself

```sh
cd tests
source venv/bin/activate
python - << 'PY'
from braid import geneses, tips, cohorts, reverse

# Same diamond as docs/CODEBASE_PRIMER.md: B and C cannot be ordered
diamond = {0: set(), 1: {0}, 2: {0}, 3: {1, 2}, 4: {3}}
print("geneses", geneses(diamond))
print("tips", tips(diamond))
print("cohorts", [sorted(c) for c in cohorts(diamond)])
# expected cohorts: [0]  [1, 2]  [3]  [4]
PY
```

Then open a fixture:

```sh
python - << 'PY'
from braid import load_braid
dag = load_braid("braids/2width.json")
print(dag["description"])
print("beads", len(dag["parents"]), "cohorts", len(dag["cohorts"]))
print("hwp", dag["highest_work_path"])
PY
```

### 5. Start the live simulator

`tests/simulator.py` grows a braid across a globe of nodes with speed-of-light
latency. `tests/simulator_api.py` streams the last ~10 cohorts to the dashboard.

```sh
cd tests
source venv/bin/activate
python simulator_api.py
```

Leave that running. It binds `0.0.0.0:65433`. In another terminal:

```sh
cd tests
source venv/bin/activate
python - << 'PY'
import asyncio, json
import websockets

async def main():
    async with websockets.connect("ws://127.0.0.1:65433/") as ws:
        for _ in range(4):
            msg = json.loads(await ws.recv())
            data = msg.get("data")
            if isinstance(data, dict):
                print(
                    msg["type"],
                    "beads", len(data.get("parents", {})),
                    "cohorts", len(data.get("cohorts", [])),
                    "hwp", len(data.get("highest_work_path", [])),
                )
            else:
                print(msg["type"], data)

asyncio.run(main())
PY
```

A healthy session looks like:

```
message Connected to braid simulator
braid_update beads 30 cohorts 10 hwp 15
braid_update beads 30 cohorts 10 hwp 15
```

The public instance `ws://french.braidpool.net:65433/` is documented in
`tests/README.md`. Treat it as optional: it may be down.

### 6. Open the dashboard (optional, recommended)

The **Braid Visualization** tab talks only to that WebSocket. Other tabs need
the Node.js API and (for Bitcoin stats) extra backends.

```sh
cd dashboard
npm install --ignore-scripts
npm run dev
```

`--ignore-scripts` skips the `postinstall` hook that rewrites `core.hooksPath`.
Open [http://localhost:3000/miner-stats](http://localhost:3000/miner-stats)
(nav: **Bead → Beads Explorer**). You should see a live DAG: beads, cohort
counts, HWP length, and an Incoming Beads table. Other tabs (Mempool, Bitcoin
Statistics, Node Health) need extra backends and will show empty data on Path 1.

Docker alternative (frontend + API + simulator):

```sh
docker-compose up --build
```

- Dashboard: http://localhost:3000 (compose maps the web service to port 80)
- Simulator: http://localhost:65433
- API: http://localhost:5000

### 7. What Path 1 does *not* do

You have not mined. No Stratum connection, no Bitcoin RPC, no payout key. You
have the same DAG objects the node and FROST design depend on.

---

## Path 2 — Mine on a laptop (CPUNet)

Do this after Path 1. You still do not need an ASIC.

There are two moving pieces besides this repo:

1. A **CPUNet Bitcoin node** with IPC (Cap'n Proto UNIX socket).
2. A **CPUNet CPU miner** that speaks Stratum v1.

### Prerequisites

- Rust via https://rust-lang.org/tools/install/ (workspace `rust-version` is 1.88)
- Cap'n Proto (`brew install capnp` on macOS)
- A C toolchain. On macOS, accept the Xcode license if `cargo` fails with
  `You have not agreed to the Xcode license agreements`:

  ```sh
  sudo xcodebuild -license
  ```

- The CPUNet Bitcoin build. Easiest local path in this repo:

  ```sh
  # Nix (optional)
  curl --proto '=https' --tlsv1.2 -sSf -L https://install.determinate.systems/nix | sh -s -- install
  nix-build cpunet_node.nix
  ```

  Or follow [docs/braidpool_setup.md](braidpool_setup.md) to build Bitcoin Core
  with `-DENABLE_IPC=ON`.

### Terminal A — Bitcoin (CPUNet)

```sh
# After nix-build:
cd result
./bin/bitcoind -cpunet -ipcbind=unix:/tmp/bitcoin-cpunet.sock -zmqpubsequence=tcp://127.0.0.1:28338 -printtoconsole
```

In another shell, create a wallet and generate an address you will use as the
Stratum username (payout address):

```sh
cd result
./bin/bitcoin-cli -cpunet createwallet cpunet
./bin/bitcoin-cli -cpunet getnewaddress
```

Keep that address. You will pass it to the miner as `user`.

### Terminal B — Braidpool node

```sh
cd node
cargo run -- \
  --network cpunet \
  --ipc-socket /tmp/bitcoin-cpunet.sock \
  --bind 127.0.0.1:6680 \
  --stratum-port 3333 \
  --rpc-bind 127.0.0.1:6682
```

What should appear in the logs:

- IPC connect to `/tmp/bitcoin-cpunet.sock`
- Stratum listening on `0.0.0.0:3333` (or the port you set)
- JSON-RPC on `127.0.0.1:6682`
- Later: `New block template` when Bitcoin hands over a template

If IPC is down, the node still starts P2P/RPC/Stratum but it cannot hand real
jobs to a miner.

Two local nodes gossiping (no miner) is `./selftest.sh` from the repo root.

### Terminal C — Talk to the node without mining

```sh
cd braidpool-cli
cargo run -- --help
cargo run -- getbraidinfo
cargo run -- gettips
cargo run -- getminerinfo
cargo run -- getbeadcount
```

`getminerinfo` is empty until a Stratum client connects.

### Terminal D — CPU miner

Clone and run [rust_cpunet_miner](https://github.com/braidpool/rust_cpunet_miner).
It applies the CPUNet PoW tweak and speaks Stratum v1:

```sh
git clone https://github.com/braidpool/rust_cpunet_miner.git
cd rust_cpunet_miner
cargo run --release -- \
  -o stratum+tcp://127.0.0.1:3333 \
  -O YOUR_CPUNet_ADDRESS:x \
  -t 4
```

`-O` is `user:password`. Braidpool treats `user` as the downstream payout
address. Password can be `x`.

Miner HTTP stats (default):

```sh
curl http://127.0.0.1:8080/api/v1/health
curl http://127.0.0.1:8080/api/v1/stats
```

When a share meets Braidpool's weak target, the node:

1. Completes a **bead** (block header + committed/uncommitted metadata).
2. Extends the in-memory DAG (`Braid::extend`).
3. Persists it and gossips it over libp2p.
4. Exposes it on RPC (`getbead`, `gettips`, `getbraidinfo`).

Watch:

```sh
cd braidpool-cli
cargo run -- getbeadcount
cargo run -- gettips
cargo run -- getbraidinfo
```

### Other networks (not CPUNet)

`node/src/mock_miner.sh` builds [pooler/cpuminer](https://github.com/pooler/cpuminer)
on Debian/Ubuntu. Then:

```sh
./minerd -a sha256d -o stratum+tcp://127.0.0.1:3333 -q -D -P
```

That path is **not** valid for `--network cpunet`.

### Audit mode (proxy, still not "join Braidpool mainnet")

```sh
cargo run -- \
  --audit \
  --upstream-host <pool-host> \
  --upstream-port 3334 \
  --upstream-username <your-btc-address>
```

This is the v0.02 "audit / upstream proxy" direction. It is not FROST and not
a decentralized payout.

---

## Path 3 — Real hardware (later)

Roadmap v0.1 wants **one device of each type**, not hashrate. Do not point a
whole farm. There is no production payout yet. See [roadmap.md](roadmap.md).

---

## How this repo tests and how you interact with it

Braidpool is tested as **layers**, not as one end-to-end "start miner" script.

```
Python braid.py  +  tests/braids/*.json
        │  same algorithms
        ▼
node/src/braid/  +  node/src/bead/   (Rust unit tests)
        │
        ▼
simulator.py  →  simulator_api.py :65433  →  dashboard DAG
        │
        ▼
Bitcoin IPC  →  Stratum :3333  →  miner  →  bead  →  P2P + RPC :6682
```

| Layer | Command | Needs Bitcoin? | What it proves |
|-------|---------|----------------|----------------|
| Braid fixtures | `pytest tests/test_braid*.py` | No | Cohort / HWP / tip math |
| Network simulator | `python tests/simulator.py` | No | Latency and difficulty on a globe of miners |
| Simulator API | `python tests/simulator_api.py` | No | Live DAG stream the dashboard consumes |
| Dashboard | `cd dashboard && npm test` / `npm run dev` | No | Visualization and UI |
| Rust node units | `cargo test -p node --lib` | No | Bead encode/validate, braid extend, P2P behaviour |
| Two-node gossip | `./selftest.sh` | ZMQ/bitcoind expected | libp2p connectivity |
| CPU mine | Path 2 above | Yes (CPUNet) | Template → Stratum → share → bead |

Interaction tools once a node is up:

- `braidpool-cli` — JSON-RPC client (`getbraidinfo`, `gettips`, `getbead`,
  `getminerinfo`, `getmininginfo`, `bitcoin` proxy, …)
- Stratum on `--stratum-port` (default 3333)
- Dashboard WebSocket for simulated (or later, live) DAG updates

There is no single "I am hashing, therefore FROST ran" path. Signing is still a
spec + research item.

---

## Where FROST fits (read this before writing signing code)

FROST is how the spec wants to **custody coinbases and authorize UHPO
payouts**. It is not how shares are found.

Current code status:

- README TODO: *Use FROST rust implementation for threshold Schnorr. Use a
  mock clock for identifying rounds.*
- Roadmap **v0.3**: "slots" key-value store for FROST signers.
- Roadmap **v0.4**: initial FROST signing using those slots.
- Node today: `CommittedMetadata.comm_pub_key` is a **hardcoded placeholder**
  in `node/src/lib.rs` when a locally mined bead is built. There is no DKG,
  no signing round, no slots store.
- Design notes: [FROST for Braidpool](https://blog.opdup.com/2023/08/22/frost-for-braidpool.html)
  (Pedersen DKG, FROST signing **without** a signature aggregator, gossip as
  the broadcast channel).
- Prior experiment: [pool2win/frost-federation](https://github.com/pool2win/frost-federation).
- Issue [#47](https://github.com/braidpool/braidpool/issues/47) (Implement
  Threshold Signature scheme) was **closed**. The concern: if Braidpool has
  less than ~34% of Bitcoin hashrate, a miner who can win 67% of *pool* shares
  can become the whole signing quorum and steal funds. Maintainers parked
  federation custody and said they were researching other options / PPLNS in
  the meantime.

So FROST is still on the README and roadmap, but it is **not** an uncontroversial
"implement the crate and merge" task. Discuss on
[Discord](https://discord.gg/pZYUDwkpPv) before wiring signing into consensus
or coinbases.

Suggested learning order toward FROST:

1. Path 1 above — cohorts and HWP are what a signer set would agree on.
2. Spec sections [Payout Authorization](braidpool_spec.md#payout-authorization)
   and [Schnorr Threshold Signatures](braidpool_spec.md#schnorr-threshold-signatures).
3. `CommittedMetadata` / `UnCommittedMetadata` (the pubkey and signature
   fields that will eventually be real).
4. Isolated `frost-secp256k1` (Zcash Foundation) experiment with a **mock
   clock** and no node integration — this matches the README TODO.
5. Only then: slots store (v0.3) and signing (v0.4), after maintainer buy-in.

---

## A good first issue (toward FROST, not FROST itself)

There is **no open "implement FROST" issue**. Taking Path 1 and then a small
DAG/node issue is the right first contribution.

Good first issues that teach the surfaces FROST will use:

| Issue | Why it is a fit |
|-------|-----------------|
| [#163](https://github.com/braidpool/braidpool/issues/163) `XOnlyPubKey` / Taproot keys | Closest open consensus issue. Signer identities are specified as taproot-style keys, not arbitrary Bitcoin pubkeys. Check if it is still assigned before starting. |
| [#507](https://github.com/braidpool/braidpool/issues/507) Incremental Highest Work Path in the DAG UI | Forces you to understand HWP and the simulator WebSocket. Scope is a bit ambiguous; ask on the issue first. |
| [#514](https://github.com/braidpool/braidpool/issues/514) Vite CJS → ESM | Small, labeled good-first-issue. Useful if you want a first merge while you read the spec. |
| [#500](https://github.com/braidpool/braidpool/issues/500) Tailwind the DAG visualization | Same DAG you ran in Path 1. |

If you want the first *FROST-shaped* ticket, do not open a PR that touches
payouts. Propose on Discord (or a new issue) something like:

> **frost: isolated DKG + sign test with mock clock**
>
> Add a workspace crate (or `node` module behind a feature flag) using
> `frost-secp256k1`. Cover Pedersen-style DKG and a 2-round sign with a mock
> clock / "wait for N messages" as in the README. No IPC, no coinbase, no
> consensus change.

That is the smallest change that matches the project's own FROST TODO without
reopening the 34% custody debate.

---

## Troubleshooting

| Symptom | Likely cause |
|---------|----------------|
| `pytest` cannot import `bidict` | Virtualenv not activated, or you are not in `tests/` |
| `matplotlib` / `numpy` build fails on 3.14 | Use current wheels, not the pinned 3.10.1 / 2.2.4 versions |
| `cargo` / `cc` : Xcode license | `sudo xcodebuild -license` |
| Simulator port in use | Something else on 65433; `lsof -i :65433` |
| Dashboard braid tab empty | `simulator_api.py` not running; UI expects `ws://localhost:65433/` |
| Node starts but miner gets no jobs | Bitcoin IPC socket missing or not CPUNet |
| `minerd -a sha256d` on CPUNet | Wrong miner. Use `rust_cpunet_miner` |
| `braidpool-cli` connection refused | Node not running, or `--rpc-bind` is not `127.0.0.1:6682` |
| `gh` / PR commands fail | `gh auth login -h github.com` |

---

## Read next

- [CODEBASE_PRIMER.md](CODEBASE_PRIMER.md) — beads, cohorts, HWP, data flow
- [overview.md](overview.md) — why a decentralized pool
- [braidpool_setup.md](braidpool_setup.md) — IPC Bitcoin build details
- [braidpool_spec.md](braidpool_spec.md) — payout authorization / FROST
- [roadmap.md](roadmap.md) — v0.3 slots, v0.4 FROST
- [CONTRIBUTING.md](../CONTRIBUTING.md) — PR format (`area: Description`)
