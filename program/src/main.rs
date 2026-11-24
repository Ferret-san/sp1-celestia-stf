//! Proves the Celestia state transition over a range of blocks.

#![no_main]
sp1_zkvm::entrypoint!(main);

use alloy_sol_types::SolValue;
use celestia_stf_primitives::{StfInput, execute, open};

pub fn main() {
    let input: StfInput = sp1_zkvm::io::read();
    let mut app = open(&input.witness).unwrap_or_else(|e| panic!("open witness: {e}"));
    let output = execute(&mut app, &input.blocks).unwrap_or_else(|e| panic!("{e}"));
    sp1_zkvm::io::commit_slice(&output.abi_encode());
}
