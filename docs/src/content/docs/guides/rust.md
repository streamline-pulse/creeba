---
title: Rust
description: The same devices, the same journal and the same cards, in Rust.
---

Creeba also exists in Rust. A Rust program and a TypeScript app speak the same language: they find each other, exchange changes and check each other’s cards. The repository tests this with each change.

| Crate | In TypeScript |
| --- | --- |
| [`creeba-core`](https://crates.io/crates/creeba-core) | `creeba-core` |
| [`creeba-iroh`](https://crates.io/crates/creeba-iroh) | `creeba-iroh-mdns` |
| [`creeba-oplog`](https://crates.io/crates/creeba-oplog) | `creeba-oplog` |
| [`creeba-mesh`](https://crates.io/crates/creeba-mesh) | `creeba-mesh` |

## Send a first change

```bash
cargo add creeba-core creeba-iroh serde_json
cargo add tokio --features full
```

```rust
use std::sync::Arc;

use creeba_core::{CreebaSync, Identity, SyncEvent};
use creeba_iroh::{IrohOptions, IrohTransport};
use serde_json::json;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let transport = IrohTransport::new(IrohOptions::default());
    let sync = CreebaSync::new(Arc::new(transport), Identity::new("till"), "my-shop");
    let mut events = sync.subscribe();
    sync.start().await?;

    while let Some(event) = events.recv().await {
        match event {
            SyncEvent::Peer(peer) => {
                println!("{} is here", peer.user_id);
                sync.broadcast(json!({ "product": "rice", "quantity": 11 }));
            }
            SyncEvent::Data { payload, .. } => println!("received {payload:?}"),
            _ => {}
        }
    }
    Ok(())
}
```

Start it next to the TypeScript program of [First steps](/getting-started/): with the same `topic`, they greet each other.

## What changes from TypeScript

- **Events** arrive through a channel, `sync.subscribe()`, instead of `sync.on`.
- **Options** have the same names, written the Rust way: `secret_key`, `allow_peer`, `bootstrap_peers`.
- **`OpStore`** and **`Projection`** are traits to implement for your database. `MemoryOpStore` and `MemoryProjection` are there to begin with.
- **`MeshSync`** receives every event through `mesh.handle(&event).await`.

There is no Prisma or WebSocket crate.

## A complete example

[`interop.rs`](https://github.com/streamline-pulse/creeba/blob/main/rust/crates/creeba-iroh/examples/interop.rs) opens a session, signs a card, keeps a journal and exchanges it with a TypeScript app. The repository runs it to check that the two get along.
