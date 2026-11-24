//! Prints the program's verification key hash (`programVKey` on-chain).

use celestia_stf_script::PROGRAM_ELF;
use sp1_sdk::{HashableKey, Prover, ProverClient, ProvingKey};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let client = ProverClient::builder().cpu().build().await;
    let pk = client.setup(PROGRAM_ELF).await?;
    println!("{}", pk.verifying_key().bytes32());
    Ok(())
}
