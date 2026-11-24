//! Host side: build [`StfInput`]s from a node's state and blocks.

pub mod devnet;

use celestia_stf_primitives::StfInput;

/// The SP1 program's ELF.
pub const PROGRAM_ELF: sp1_sdk::Elf = sp1_sdk::include_elf!("celestia-stf-program");

/// Size summary of an input, for logs.
#[must_use]
pub fn describe(input: &StfInput) -> String {
    let tx_bytes: usize = input.blocks.iter().flat_map(|b| &b.txs).map(Vec::len).sum();
    format!(
        "{} block(s), {} tx bytes, witness {} entries / {} bytes",
        input.blocks.len(),
        tx_bytes,
        input.witness.entries.len(),
        input.witness.byte_size(),
    )
}
