// one-off: mempool status + UTXO-set membership + optional chain walk for a txid
use std::str::FromStr;

use celenium_grpc_client::GrpcClient;
use celenium_rpc_core::api::rpc::RpcApi;
use celenium_rpc_core::{RpcAddress, RpcTransactionId};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let url = args.next().ok_or("url")?;
    let txid = RpcTransactionId::from_str(&args.next().ok_or("txid")?)?;
    let scan: usize = args.next().unwrap_or_else(|| "0".to_string()).parse()?;
    let address = args.next();

    let client = GrpcClient::connect(url).await?;
    let count = client.get_block_count().await?;
    let dag = client.get_block_dag_info().await?;
    println!("blockCount={} virtualDaa={} sink={}", count.block_count, dag.virtual_daa_score, dag.sink);

    match client.get_mempool_entry(txid, true, false).await {
        Ok(_) => println!("MEMPOOL: still unconfirmed"),
        Err(_) => println!("MEMPOOL: absent (confirmed or dropped)"),
    }

    if let Some(addr) = address {
        let addr = RpcAddress::try_from(addr.as_str())?;
        let utxos = client.get_utxos_by_addresses(vec![addr]).await?;
        let hit = utxos.iter().any(|u| u.outpoint.transaction_id == txid);
        println!("utxo_contains_tx={hit} utxo_count={} (a confirmed tx leaves its unspent output here)", utxos.len());
    }

    let mut hash = dag.sink;
    for i in 0..scan {
        let block = match client.get_block(hash, true).await {
            Ok(b) => b,
            Err(err) => {
                println!("walk stopped after {i} blocks: {err}");
                break;
            }
        };
        let hit = block.transactions.iter().any(|tx| tx.verbose_data.as_ref().is_some_and(|v| v.transaction_id == txid));
        if hit {
            println!("FOUND tx in block {} daa={} time={}", hash, block.header.daa_score, block.header.timestamp);
            return Ok(());
        }
        match block.header.parents_by_level.first().and_then(|lvl| lvl.first()) {
            Some(parent) => hash = *parent,
            None => break,
        }
    }
    if scan > 0 {
        println!("NOT FOUND in the last {scan} blocks of the selected chain");
    }
    Ok(())
}
