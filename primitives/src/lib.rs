//! The Celestia state transition function as a pure function of a witness.
//!
//! [`execute`] runs a contiguous range of blocks through celestia-rs's
//! [`app::App`] on top of a [`Witness`]: the key/value pairs of the
//! application database the blocks read. The SP1 program calls it inside
//! the zkVM and the host calls it natively to test inputs before proving.
//!
//! Soundness rests on three checks:
//!
//! 1. The witness is opened with IAVL node verification on, so every node
//!    the state machine reads is checked against the hash its parent commits
//!    to, up to the multistore commit info whose hash is the app hash.
//! 2. The first block's header commits to that app hash, and every later
//!    header links to its parent by `last_block_id` and commits to the app
//!    hash the previous block produced.
//! 3. Every block passes `ProcessProposal`, which rebuilds the data square
//!    from the transactions and rejects a data root other than the header's
//!    `data_hash`, before it is finalized.
//!
//! The per-block `CommitInfo` (last-commit votes) and `Misbehavior` are not
//! yet derived from the block's `LastCommit` and evidence; they are hashed
//! into [`StfOutput::consensusInputsHash`] so a verifier can see exactly what
//! was assumed. See the README.

pub mod witness;

use alloy_sol_types::sol;
use app::App;
use celestia_proto::celestia_core_proto::tendermint::abci::response_process_proposal::ProposalStatus;
use celestia_proto::celestia_core_proto::tendermint::abci::{
    CommitInfo, Misbehavior, RequestFinalizeBlock, RequestProcessProposal,
};
use celestia_proto::celestia_core_proto::tendermint::types::Header as HeaderProto;
use prost::Message;
use serde::{Deserialize, Serialize};

pub use witness::Witness;

/// One block to execute.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BlockInput {
    /// `tendermint.types.Header`, protobuf encoded.
    pub header: Vec<u8>,
    /// The block's transactions as `ProcessProposal` sees them: blob
    /// transactions with their blobs.
    pub txs: Vec<Vec<u8>>,
    /// The original data square's width.
    pub square_size: u64,
    /// `abci.CommitInfo` for the block's last commit, protobuf encoded.
    pub last_commit: Vec<u8>,
    /// `abci.Misbehavior` entries, protobuf encoded.
    pub misbehavior: Vec<Vec<u8>>,
}

/// Everything the program reads.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StfInput {
    /// The application database entries the blocks read, before the first.
    pub witness: Witness,
    /// Blocks `h, h + 1, ...` where `h - 1` is the witness's latest version.
    pub blocks: Vec<BlockInput>,
}

sol! {
    /// Public values of a state transition proof.
    #[derive(Debug, Default, PartialEq, Eq)]
    struct StfOutput {
        /// SHA-256 of the chain ID.
        bytes32 chainIdHash;
        /// Height of the first executed block.
        uint64 startHeight;
        /// Height of the last executed block.
        uint64 endHeight;
        /// `last_block_id.hash` of the first executed block's header.
        bytes32 parentHeaderHash;
        /// Hash of the first executed block's header.
        bytes32 startHeaderHash;
        /// Hash of the last executed block's header.
        bytes32 endHeaderHash;
        /// App hash before the first block (`app_hash` of its header).
        bytes32 preAppHash;
        /// App hash after the last block (`app_hash` of the next header).
        bytes32 postAppHash;
        /// Hash chain over every block's `CommitInfo` and `Misbehavior`.
        bytes32 consensusInputsHash;
    }
}

/// Why a state transition could not be proven.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The input names no blocks.
    #[error("no blocks to execute")]
    NoBlocks,
    /// A protobuf field did not decode.
    #[error("decode {0}: {1}")]
    Decode(&'static str, prost::DecodeError),
    /// A header is malformed or does not chain to the state.
    #[error("block {height}: {reason}")]
    Header {
        /// Height of the offending block.
        height: i64,
        /// What did not match.
        reason: String,
    },
    /// `ProcessProposal` rejected a block.
    #[error("block {0}: rejected by ProcessProposal")]
    Rejected(i64),
    /// The state machine returned an error.
    #[error("block {height}: {source}")]
    App {
        /// Height of the offending block.
        height: i64,
        /// The state machine's error.
        source: Box<dyn std::error::Error + Send + Sync>,
    },
}

fn header_err(height: i64, reason: impl Into<String>) -> Error {
    Error::Header {
        height,
        reason: reason.into(),
    }
}

fn app_err(height: i64, source: impl std::fmt::Display) -> Error {
    Error::App {
        height,
        source: source.to_string().into(),
    }
}

fn bytes32(height: i64, field: &str, bytes: &[u8]) -> Result<[u8; 32], Error> {
    bytes
        .try_into()
        .map_err(|_| header_err(height, format!("{field} is not 32 bytes")))
}

/// Opens [`App`] on `witness` with IAVL node verification.
pub fn open(witness: &Witness) -> Result<App, Error> {
    let options = app::AppOptions {
        store: multistore::StoreOptions {
            pruning: multistore::PruningOptions::nothing(),
            verify_nodes: true,
            ..multistore::StoreOptions::default()
        },
        ..app::AppOptions::default()
    };
    App::open_backend(witness.backend(), &options).map_err(|e| app_err(0, e))
}

/// Executes `blocks` on `app` and returns the public values.
pub fn execute(app: &mut App, blocks: &[BlockInput]) -> Result<StfOutput, Error> {
    let first = blocks.first().ok_or(Error::NoBlocks)?;
    let first_header =
        HeaderProto::decode(first.header.as_slice()).map_err(|e| Error::Decode("header", e))?;
    let mut output = StfOutput {
        chainIdHash: hash::sha256(app.chain_id().as_bytes()).into(),
        startHeight: u64::try_from(first_header.height).unwrap_or(0),
        ..StfOutput::default()
    };
    let mut parent: Option<Vec<u8>> = None;
    let mut consensus_inputs = [0u8; 32];
    for block in blocks {
        let header_hash = execute_block(app, block, parent.as_deref(), &mut consensus_inputs)?;
        let info = app.info();
        if parent.is_none() {
            output.startHeaderHash = header_hash.into();
        }
        output.endHeight = u64::try_from(info.last_block_height).unwrap_or(0);
        output.endHeaderHash = header_hash.into();
        output.postAppHash = bytes32(
            info.last_block_height,
            "app hash",
            &info.last_block_app_hash,
        )?
        .into();
        parent = Some(header_hash.to_vec());
    }
    output.preAppHash = bytes32(first_header.height, "app_hash", &first_header.app_hash)?.into();
    let parent_hash = first_header
        .last_block_id
        .as_ref()
        .map_or(&[][..], |id| id.hash.as_slice());
    output.parentHeaderHash =
        bytes32(first_header.height, "last_block_id.hash", parent_hash)?.into();
    output.consensusInputsHash = consensus_inputs.into();
    Ok(output)
}

/// A block transaction as celestia-core passes it to `FinalizeBlock`: a
/// blob transaction without its blobs, any other transaction as is.
fn finalized_tx(tx: &[u8]) -> Vec<u8> {
    match txdecode::unmarshal_blob_tx(tx) {
        Some(Ok(blob_tx)) => blob_tx.tx.to_vec(),
        _ => tx.to_vec(),
    }
}

/// Checks `block`'s header against the state and its parent, then runs
/// `ProcessProposal`, `FinalizeBlock` and `Commit`. Returns the header hash.
fn execute_block(
    app: &mut App,
    block: &BlockInput,
    parent: Option<&[u8]>,
    consensus_inputs: &mut [u8; 32],
) -> Result<[u8; 32], Error> {
    let proto =
        HeaderProto::decode(block.header.as_slice()).map_err(|e| Error::Decode("header", e))?;
    let height = proto.height;
    let header = ctypes::header::Header::from_proto(&proto)
        .map_err(|e| header_err(height, format!("invalid header: {e}")))?;
    let header_hash = bytes32(
        height,
        "header hash",
        &header
            .hash()
            .ok_or_else(|| header_err(height, "header has no validators hash"))?,
    )?;

    let info = app.info();
    if height != info.last_block_height + 1 {
        return Err(header_err(
            height,
            format!("state is at height {}", info.last_block_height),
        ));
    }
    if proto.chain_id != app.chain_id() {
        return Err(header_err(height, "chain ID does not match the state"));
    }
    if proto.app_hash != info.last_block_app_hash {
        return Err(header_err(height, "app_hash does not match the state"));
    }
    if let Some(parent) = parent {
        let last_block = proto.last_block_id.as_ref().map(|id| id.hash.as_slice());
        if last_block != Some(parent) {
            return Err(header_err(
                height,
                "last_block_id does not link to the previous block",
            ));
        }
    }

    let last_commit = CommitInfo::decode(block.last_commit.as_slice())
        .map_err(|e| Error::Decode("last commit", e))?;
    let misbehavior = block
        .misbehavior
        .iter()
        .map(|m| Misbehavior::decode(m.as_slice()).map_err(|e| Error::Decode("misbehavior", e)))
        .collect::<Result<Vec<_>, _>>()?;
    if header.evidence_hash == hash::sha256(&[]) && !misbehavior.is_empty() {
        return Err(header_err(
            height,
            "misbehavior in a block without evidence",
        ));
    }
    let mut chained = consensus_inputs.to_vec();
    chained.extend_from_slice(&hash::sha256(&block.last_commit));
    for m in &block.misbehavior {
        chained.extend_from_slice(&hash::sha256(m));
    }
    *consensus_inputs = hash::sha256(&chained);

    let process = RequestProcessProposal {
        txs: block.txs.clone(),
        proposed_last_commit: Some(last_commit.clone()),
        misbehavior: misbehavior.clone(),
        hash: header_hash.to_vec(),
        height,
        time: proto.time,
        next_validators_hash: proto.next_validators_hash.clone(),
        proposer_address: proto.proposer_address.clone(),
        square_size: block.square_size,
        data_root_hash: proto.data_hash.clone(),
        header: Some(proto.clone()),
    };
    let status = app
        .process_proposal(&process)
        .map_err(|e| app_err(height, e))?
        .status;
    if status != ProposalStatus::Accept as i32 {
        return Err(Error::Rejected(height));
    }
    app.finalize_block(RequestFinalizeBlock {
        txs: block.txs.iter().map(|tx| finalized_tx(tx)).collect(),
        decided_last_commit: Some(last_commit),
        misbehavior,
        hash: header_hash.to_vec(),
        height,
        time: proto.time,
        next_validators_hash: proto.next_validators_hash.clone(),
        proposer_address: proto.proposer_address.clone(),
        header: Some(proto),
    })
    .map_err(|e| app_err(height, e))?;
    app.commit().map_err(|e| app_err(height, e))?;
    Ok(header_hash)
}
