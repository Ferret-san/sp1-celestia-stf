//! Inputs from celestia-rs's recorded Go devnet scenarios
//! (`conformance/fixtures/devnet/<scenario>/abci.rec`).
//!
//! The scenario is replayed natively up to the block before the range, then
//! the range is executed once more on a fresh [`App`] opened over a
//! [`RecordingBackend`]: what that run reads is the witness.

use std::collections::BTreeMap;
use std::sync::Arc;

use anyhow::{Context, bail};
use app::App;
use celestia_proto::celestia_core_proto::abci::{request, response};
use celestia_stf_primitives::witness::RecordingBackend;
use celestia_stf_primitives::{BlockInput, StfInput, StfOutput, execute, open};
use kvdb::{KvBackend, MemBackend};
use prost::Message;

/// What Go recorded for one height.
#[derive(Debug, Default)]
struct Recorded {
    block: BlockInput,
    finalized: bool,
    app_hash: Option<Vec<u8>>,
}

/// An input for blocks `start..=end` of `scenario`, with the app hash Go
/// committed after `end`.
pub struct DevnetInput {
    /// The program input.
    pub input: StfInput,
    /// Go's app hash after the last block.
    pub expected_app_hash: Vec<u8>,
}

fn recorded_blocks(scenario: &str) -> anyhow::Result<BTreeMap<i64, Recorded>> {
    let mut blocks: BTreeMap<i64, Recorded> = BTreeMap::new();
    for ex in devnet_conformance::load_exchanges(scenario)? {
        match (ex.request.value, ex.response.value) {
            (Some(request::Value::ProcessProposal(r)), _) => {
                let Some(header) = r.header else { continue };
                let block = &mut blocks.entry(r.height).or_default().block;
                block.header = header.encode_to_vec();
                block.square_size = r.square_size;
                block.txs = r.txs;
            }
            (
                Some(request::Value::FinalizeBlock(r)),
                Some(response::Value::FinalizeBlock(resp)),
            ) => {
                let entry = blocks.entry(r.height).or_default();
                entry.block.last_commit = r.decided_last_commit.unwrap_or_default().encode_to_vec();
                entry.block.misbehavior =
                    r.misbehavior.iter().map(Message::encode_to_vec).collect();
                entry.finalized = true;
                entry.app_hash = Some(resp.app_hash);
            }
            _ => {}
        }
    }
    Ok(blocks)
}

/// Builds the input proving blocks `start..=end` of `scenario`.
pub fn input(scenario: &str, start: i64, end: i64) -> anyhow::Result<DevnetInput> {
    if start < 2 || end < start {
        bail!("need 2 <= start <= end");
    }
    let recorded = recorded_blocks(scenario)?;
    let mut blocks = Vec::new();
    for height in start..=end {
        let r = recorded
            .get(&height)
            .with_context(|| format!("height {height} not recorded"))?;
        if r.block.header.is_empty() || !r.finalized {
            bail!("height {height}: no ProcessProposal header or FinalizeBlock in the recording");
        }
        blocks.push(r.block.clone());
    }
    let expected_app_hash = recorded
        .get(&end)
        .and_then(|r| r.app_hash.clone())
        .context("no app hash for the last block")?;

    let db: Arc<dyn KvBackend> = Arc::new(MemBackend::new());
    let options = app::AppOptions {
        store: multistore::StoreOptions {
            pruning: multistore::PruningOptions::nothing(),
            ..multistore::StoreOptions::default()
        },
        ..app::AppOptions::default()
    };
    let mut node = App::open_backend(Arc::clone(&db), &options)?;
    let report = devnet_conformance::replay::replay_into(scenario, &mut node, 0, Some(start - 1))?;
    if let Some(height) = report.first_mismatch {
        bail!("native replay diverged from Go at height {height}");
    }
    drop(node);

    let recording = RecordingBackend::new(db);
    let mut app = App::open_backend(Arc::new(recording.clone()), &options_verified(&options))?;
    execute(&mut app, &blocks)?;
    Ok(DevnetInput {
        input: StfInput {
            witness: recording.witness(),
            blocks,
        },
        expected_app_hash,
    })
}

fn options_verified(options: &app::AppOptions) -> app::AppOptions {
    let mut options = options.clone();
    options.store.verify_nodes = true;
    options
}

/// Runs the input natively on its witness alone, as the program does.
pub fn execute_native(input: &StfInput) -> anyhow::Result<StfOutput> {
    let mut app = open(&input.witness)?;
    Ok(execute(&mut app, &input.blocks)?)
}
