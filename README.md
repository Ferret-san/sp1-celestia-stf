# sp1-celestia-stf

Proves Celestia's state transition function with [SP1](https://github.com/succinctlabs/sp1),
running the [celestia-rs](https://github.com/celestiaorg/celestia-rs) state machine inside the
zkVM. Paired with [SP1Blobstream](https://github.com/succinctlabs/sp1-blobstream), which proves
Celestia consensus, an EVM contract gets both halves: which headers the validators signed, and
that executing those blocks really produces the app hash they committed to.

```mermaid
flowchart LR
  subgraph Host
    N[celestia-rs state at h-1] -->|RecordingBackend| W[witness]
    B[blocks h..e] --> I[StfInput]
    W --> I
  end
  I --> P["SP1 program<br/>ProcessProposal + FinalizeBlock + Commit<br/>for every block"]
  P -->|StfOutput + proof| C[CelestiaStateVerifier]
  BS[SP1Blobstream<br/>blockHeightToHeaderHash] --> C
  C --> S["appHashAfter[e]"]
```

## How it works

**Stateless execution.** celestia-rs opens its application state through a `KvBackend`. The host
runs the blocks once against the node's database wrapped in a `RecordingBackend`, and every entry
read becomes the witness. Inside the zkVM, `App::open_backend` runs over an in-memory database
holding only the witness, and the program calls `ProcessProposal`, `FinalizeBlock` and `Commit`
exactly as a validator would.

**What the program checks** ([primitives/src/lib.rs](primitives/src/lib.rs)):

1. *The pre-state is authentic.* The witness is opened with IAVL node verification. Every node the
   state machine reads is checked against the hash its parent commits to, including the height and
   size of siblings that are not loaded, all the way up to the multistore commit info. That commit
   info's hash is the app hash.
2. *The blocks are a real chain on top of that state.* The first header's `app_hash` must equal the
   witness's app hash. Each later header must link to its parent through `last_block_id` and commit to
   the app hash the previous block produced.
3. *The blocks are valid.* Each block must pass `ProcessProposal`, which rebuilds the data square from
   the transactions and compares the result with the header's `data_hash`. It also checks blob share
   commitments and runs the ante handlers, so the transactions executed are the ones the header
   commits to.

The public values (`StfOutput`, ABI encoded) are the chain ID hash, the range, the parent, first and
last header hashes, the pre- and post-state app hashes, and `consensusInputsHash`.

**On-chain** ([contracts/src/CelestiaStateVerifier.sol](contracts/src/CelestiaStateVerifier.sol)), a
range is accepted when all of the following hold:

- its last header hash equals `SP1Blobstream.blockHeightToHeaderHash(endHeight)`, so consensus
  comes from Blobstream;
- it starts right after the last proven block, on that block's header and post-state;
- the SP1 proof verifies.

`appHashAfter[h]` is then a Celestia state root that ICS-23 proofs of account, blob, or bridge
state can be verified against.

## Trust assumptions and known gaps

- **Last-commit votes and misbehavior are inputs, not yet derived.** `FinalizeBlock` needs each
  block's `CommitInfo` (who signed the previous block; it drives distribution and slashing) and its
  `Misbehavior` list. The program does not yet rebuild them from the block's `LastCommit`, the
  validator set and the evidence. It hashes them into `consensusInputsHash`, so the proof states
  exactly what it assumed. It does reject misbehavior in a block whose `evidence_hash` is empty.
  Closing this gap is the next milestone.
- **Blobstream checkpoints only.** A range must end at a height SP1Blobstream has stored a header
  for. The header chain inside the proof covers every block before that height.
- **celestia-rs fidelity.** The proof attests to celestia-rs's execution. celestia-rs checks
  app-hash parity with Go celestia-app by replaying recorded devnets, following Mocha and mainnet,
  and differential fuzzing. A divergence between celestia-rs and Go would make proofs fail. It
  cannot make a wrong state verify, because the post-state must chain into Blobstream-signed
  headers.

## celestia-rs changes

The program needs three changes to celestia-rs. They are kept as a patch in
[patches/celestia-rs](patches/celestia-rs) until they land upstream:

- `abci-server`: the tokio socket server is compiled only off `target_os = "zkvm"`. The
  `Application` trait stays.
- `crypto`: in the zkVM, secp256k1 runs on SP1's patched `k256` (its secp256k1 precompiles)
  instead of libsecp256k1. Cosmos's rules for `r`/`s` reduction and low-S are applied the same way.
  BLS12-381 (blst) is left out of the guest because the state machine never uses it.
- `iavl` / `multistore`: `NodeDb::with_verification` and `StoreOptions::verify_nodes`, the
  verified loads described above. This includes tamper tests.

`scripts/celestia-rs.sh` clones celestia-rs at the pinned revision into `./celestia-rs` and applies
the patch.

## Layout

| Path | What |
|---|---|
| `primitives/` | `StfInput`, `StfOutput`, the witness backends, and `execute`. The program and the host share this code. |
| `program/` | The SP1 program. |
| `script/` | Host: builds inputs, runs them natively or in the SP1 executor, and proves. |
| `contracts/` | `CelestiaStateVerifier` (Foundry). |

## Usage

Requirements: Rust, [SP1](https://docs.succinct.xyz/docs/sp1/getting-started/install)
(`sp1up`), `protoc`, and Foundry for the contracts.

```sh
scripts/celestia-rs.sh

# Blocks 10..=14 of celestia-rs's recorded Go devnet "blob" scenario: build the
# witness, run natively, run in the SP1 executor, and compare the app hash with Go's.
cargo run --release --bin devnet -- --scenario blob --start 10 --end 14 --mode execute

# Groth16 proof for on-chain verification (SP1_PROVER=network with a prover network key,
# or a local GPU prover).
SP1_PROVER=network cargo run --release --bin devnet -- --scenario blob --start 10 --mode prove

# Program verification key (CelestiaStateVerifier.programVKey).
cargo run --release --bin vkey

cargo test --release -p celestia-stf-script   # witness and tamper tests
(cd contracts && forge test)
```

Executor results on the `blob` devnet (celestia-app v10.4.0 recording):

| Blocks | Tx bytes | Witness | Cycles | App hash after |
|---|---|---|---|---|
| 10 | 4 KB | 447 entries / 30 KB | 128M | matches Go (`dc7f0a33…`) |
| 10..=14 | 294 KB | 447 entries / 30 KB | 388M | matches Go (`fa8a530b…`) |

## Roadmap

1. Derive `CommitInfo` from `LastCommit` and the validator set (`last_commit_hash`, the previous
   header's `validators_hash`), and derive `Misbehavior` from the evidence (`evidence_hash`). After
   that, `consensusInputsHash` goes away.
2. A live-network host: build witnesses from a celestia-rs node's database at `h-1` and fetch blocks
   over RPC, for Mocha and then mainnet.
3. Proving cost: measure large blob squares, aggregate ranges with SP1 recursion, and drop old
   root records from the witness.
4. Upstream the celestia-rs patch, then replace the path dependencies with a git dependency.
