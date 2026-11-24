//! End-to-end checks on a recorded Go devnet: the witness alone reproduces
//! Go's app hash, and no change to the witness yields a different result.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use celestia_stf_script::devnet;

#[test]
fn witness_reproduces_go_app_hash() {
    let devnet = devnet::input("blob", 10, 11).unwrap();
    let output = devnet::execute_native(&devnet.input).unwrap();
    assert_eq!(
        output.postAppHash.as_slice(),
        devnet.expected_app_hash.as_slice()
    );
    assert_eq!((output.startHeight, output.endHeight), (10, 11));
}

/// Flips one byte of each witness entry in turn. The run must either fail
/// or produce exactly the honest output: entries whose change goes
/// unnoticed (old roots, the commit timestamp, child keys of nodes only
/// read for their hash) must also be entries the execution never uses.
#[test]
fn tampered_witness_cannot_change_the_result() {
    let devnet = devnet::input("blob", 10, 10).unwrap();
    let honest = devnet::execute_native(&devnet.input).unwrap();
    let mut rejected = 0;
    for i in 0..devnet.input.witness.entries.len() {
        for position in [0.25, 0.5, 1.0] {
            let mut input = devnet.input.clone();
            let value = &mut input.witness.entries[i].1;
            if value.is_empty() {
                continue;
            }
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                clippy::cast_precision_loss
            )]
            let at = ((value.len() as f64 * position) as usize).min(value.len() - 1);
            value[at] ^= 1;
            match devnet::execute_native(&input) {
                Err(_) => rejected += 1,
                Ok(output) => assert_eq!(output, honest, "entry {i} byte {at} changed the result"),
            }
        }
    }
    assert!(rejected > 0);
}
