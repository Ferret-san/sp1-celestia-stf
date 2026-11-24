//! Proves blocks of a recorded Go devnet scenario.
//!
//! ```sh
//! cargo run --release --bin devnet -- --scenario blob --start 10 --end 10 --mode execute
//! ```

use alloy_sol_types::SolValue;
use anyhow::{Context, ensure};
use celestia_stf_primitives::StfOutput;
use celestia_stf_script::{PROGRAM_ELF, describe, devnet};
use clap::{Parser, ValueEnum};
use sp1_sdk::{ProveRequest, Prover, ProverClient, ProvingKey, SP1Stdin};

#[derive(Clone, Copy, Debug, ValueEnum)]
enum Mode {
    /// Run the state transition natively on the witness only.
    Native,
    /// Run the program in the SP1 executor (no proof).
    Execute,
    /// Generate a Groth16 proof for on-chain verification.
    Prove,
}

#[derive(Parser)]
struct Args {
    /// Scenario under celestia-rs's `conformance/fixtures/devnet`.
    #[arg(long, default_value = "blob")]
    scenario: String,
    /// First block to prove.
    #[arg(long)]
    start: i64,
    /// Last block to prove (defaults to `start`).
    #[arg(long)]
    end: Option<i64>,
    #[arg(long, value_enum, default_value = "execute")]
    mode: Mode,
}

fn check(output: &StfOutput, expected: &[u8]) -> anyhow::Result<()> {
    println!("{output:#?}");
    ensure!(
        output.postAppHash.as_slice() == expected,
        "post app hash {} does not match Go's {}",
        hex::encode(output.postAppHash),
        hex::encode(expected)
    );
    println!("post app hash matches Go: {}", hex::encode(expected));
    Ok(())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    sp1_sdk::utils::setup_logger();
    let args = Args::parse();
    let end = args.end.unwrap_or(args.start);
    let devnet = devnet::input(&args.scenario, args.start, end)?;
    println!("input: {}", describe(&devnet.input));

    let native = devnet::execute_native(&devnet.input)?;
    check(&native, &devnet.expected_app_hash)?;
    if matches!(args.mode, Mode::Native) {
        return Ok(());
    }

    let mut stdin = SP1Stdin::new();
    stdin.write(&devnet.input);
    let client = ProverClient::from_env().await;
    let elf = PROGRAM_ELF;
    match args.mode {
        Mode::Native => unreachable!(),
        Mode::Execute => {
            let (public_values, report) = client.execute(elf, stdin).await?;
            let output =
                StfOutput::abi_decode(public_values.as_slice()).context("decode public values")?;
            ensure!(output == native, "zkVM output differs from the native run");
            check(&output, &devnet.expected_app_hash)?;
            println!("cycles: {}", report.total_instruction_count());
            println!("public values: 0x{}", hex::encode(public_values.as_slice()));
        }
        Mode::Prove => {
            let pk = client.setup(elf).await?;
            let proof = client.prove(&pk, stdin).groth16().await?;
            client.verify(&proof, pk.verifying_key(), None)?;
            let output = StfOutput::abi_decode(proof.public_values.as_slice())?;
            check(&output, &devnet.expected_app_hash)?;
            proof.save(format!("proof-{}-{}-{end}.bin", args.scenario, args.start))?;
        }
    }
    Ok(())
}
