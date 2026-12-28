//! Audit gap: pindai N blok ke belakang dari sink, cetak semua kandidat payload Deposit.
//! Dipakai untuk memeriksa apakah ada deposit L1 yang terlewat selama relayer downtime.

use celenium_consensus_core::tx::Transaction;
use celenium_evm_relayer::l1::entry_from_tx;
use celenium_hashes::Hash;
use celenium_rpc_core::api::rpc::RpcApi;
use celenium_wrpc_client::client::{ConnectOptions, ConnectStrategy};
use celenium_wrpc_client::prelude::{NetworkId, NetworkType};
use celenium_wrpc_client::{CeleniumRpcClient, WrpcEncoding};
use std::time::Duration;

#[tokio::main]
async fn main() {
    let n: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(200);
    let url = std::env::var("CELENIUM_WRPC").unwrap_or_else(|_| "ws://127.0.0.1:27110".into());
    let c = CeleniumRpcClient::new(WrpcEncoding::Borsh, Some(url.as_str()), None, Some(NetworkId::new(NetworkType::Mainnet)), None).unwrap();
    let opts = ConnectOptions {
        block_async_connect: true,
        connect_timeout: Some(Duration::from_millis(5_000)),
        strategy: ConnectStrategy::Fallback,
        ..Default::default()
    };
    c.connect(Some(opts)).await.unwrap();
    let info = c.get_block_dag_info().await.unwrap();
    let script = std::env::var("BRIDGE_L1_ADDRESS").ok().map(|a| {
        let addr = celenium_addresses::Address::try_from(a.as_str()).unwrap();
        celenium_txscript::pay_to_address_script(&addr).script().to_vec()
    });
    let mut cur = Hash::from_slice(&info.sink.as_bytes());
    for i in 0..n {
        let b = c.get_block(cur, true).await.unwrap();
        for rtx in b.transactions {
            if let Ok(tx) = Transaction::try_from(rtx) {
                if let Some(dep) = entry_from_tx(&tx, script.as_deref()) {
                    println!("{} dist={} amount={} to=0x{}", tx.id(), i, dep.amount, hex::encode(dep.l2_address));
                }
            }
        }
        cur = match b.header.parents_by_level.first().and_then(|l| l.first()).copied() {
            Some(p) => p,
            None => break,
        };
    }
    eprintln!("done n={n}");
}
