//! Probe ringan DAG node L1: cetak pruning point global + pruning_point field
//! pada header beberapa blok terakhir di rantai terpilih. Dipakai untuk mengaudit
//! kenapa pruning point node utama tidak pernah bergerak.

use celenium_hashes::Hash;
use celenium_rpc_core::api::rpc::RpcApi;
use celenium_wrpc_client::client::{ConnectOptions, ConnectStrategy};
use celenium_wrpc_client::prelude::{NetworkId, NetworkType};
use celenium_wrpc_client::{CeleniumRpcClient, WrpcEncoding};
use std::time::Duration;

#[tokio::main]
async fn main() {
    let url = std::env::var("CELENIUM_WRPC").unwrap_or_else(|_| "ws://127.0.0.1:27110".into());
    let n: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(8);
    let c = CeleniumRpcClient::new(WrpcEncoding::Borsh, Some(url.as_str()), None, Some(NetworkId::new(NetworkType::Mainnet)), None).unwrap();
    let opts = ConnectOptions {
        block_async_connect: true,
        connect_timeout: Some(Duration::from_millis(5_000)),
        strategy: ConnectStrategy::Fallback,
        ..Default::default()
    };
    c.connect(Some(opts)).await.unwrap();
    let info = c.get_block_dag_info().await.unwrap();
    println!(
        "sink={} pp={} vdaa={} blocks={} headers={} diff={}",
        info.sink, info.pruning_point_hash, info.virtual_daa_score, info.block_count, info.header_count, info.difficulty
    );
    let mut cur = Hash::from_slice(&info.sink.as_bytes());
    for i in 0..n {
        let b = c.get_block(cur, false).await.unwrap();
        let h = &b.header;
        println!(
            "{} hash={} daa={} blue={} pp={} ts={}",
            i, h.hash, h.daa_score, h.blue_score, h.pruning_point, h.timestamp
        );
        cur = match h.parents_by_level.first().and_then(|l| l.first().copied()) {
            Some(p) => p,
            None => break,
        };
    }
}
