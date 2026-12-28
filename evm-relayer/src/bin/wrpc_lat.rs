//! Alat ukur latency wRPC: connect, dag_info, lalu n x get_block penuh lewat selected parent.
//! Dipakai untuk mendiagnosa tick relayer yang timeout di jalur tunnel.

use celenium_hashes::Hash;
use celenium_rpc_core::api::rpc::RpcApi;
use celenium_wrpc_client::client::{ConnectOptions, ConnectStrategy};
use celenium_wrpc_client::prelude::{NetworkId, NetworkType};
use celenium_wrpc_client::{CeleniumRpcClient, WrpcEncoding};
use std::time::{Duration, Instant};

#[tokio::main]
async fn main() {
    let url = std::env::args().nth(1).unwrap_or_else(|| "ws://127.0.0.1:27110".into());
    let n: usize = std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(10);
    let c = CeleniumRpcClient::new(WrpcEncoding::Borsh, Some(url.as_str()), None, Some(NetworkId::new(NetworkType::Mainnet)), None).unwrap();
    let opts = ConnectOptions {
        block_async_connect: true,
        connect_timeout: Some(Duration::from_millis(5_000)),
        strategy: ConnectStrategy::Fallback,
        ..Default::default()
    };
    let t = Instant::now();
    c.connect(Some(opts)).await.unwrap();
    println!("connect {} ms", t.elapsed().as_millis());
    let t = Instant::now();
    let info = c.get_block_dag_info().await.unwrap();
    println!("dag_info {} ms (blocks {}) sink {}", t.elapsed().as_millis(), info.block_count, info.sink);
    if let Some(h) = std::env::args().nth(3) {
        let bytes = hex::decode(&h).unwrap();
        let hash = Hash::from_slice(&bytes);
        let v = c.get_virtual_chain_from_block(hash, false, None).await.unwrap();
        println!("added_since {}: {} blok", &h[..16], v.added_chain_block_hashes.len());
    }
    let mut cur = Hash::from_slice(&info.sink.as_bytes());
    let mut total = Duration::ZERO;
    let mut done = 0usize;
    for i in 0..n {
        let t = Instant::now();
        let b = c.get_block(cur, true).await.unwrap();
        let el = t.elapsed();
        total += el;
        done += 1;
        if i < 3 {
            println!("get_block[{i}] {} ms txs={} parents={}", el.as_millis(), b.transactions.len(), b.header.parents_by_level.len());
        }
        cur = match b.header.parents_by_level.first().and_then(|l| l.first()).copied() {
            Some(p) => p,
            None => break,
        };
    }
    println!("avg get_block {:.0} ms over {} calls", total.as_millis() as f64 / done.max(1) as f64, done);
}
