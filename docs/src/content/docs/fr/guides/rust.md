---
title: Rust
description: Les mêmes appareils, le même journal et les mêmes cartes, en Rust.
---

Creeba existe aussi en Rust. Un programme Rust et une application TypeScript parlent la même langue : ils se trouvent, s’échangent des changements et vérifient leurs cartes. Le dépôt le teste à chaque modification.

| Crate | En TypeScript |
| --- | --- |
| [`creeba-core`](https://crates.io/crates/creeba-core) | `creeba-core` |
| [`creeba-iroh`](https://crates.io/crates/creeba-iroh) | `creeba-iroh-mdns` |
| [`creeba-oplog`](https://crates.io/crates/creeba-oplog) | `creeba-oplog` |
| [`creeba-mesh`](https://crates.io/crates/creeba-mesh) | `creeba-mesh` |

## Envoyer un premier changement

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
    let sync = CreebaSync::new(Arc::new(transport), Identity::new("caisse"), "ma-boutique");
    let mut events = sync.subscribe();
    sync.start().await?;

    while let Some(event) = events.recv().await {
        match event {
            SyncEvent::Peer(peer) => {
                println!("{} est là", peer.user_id);
                sync.broadcast(json!({ "product": "riz", "quantity": 11 }));
            }
            SyncEvent::Data { payload, .. } => println!("reçu {payload:?}"),
            _ => {}
        }
    }
    Ok(())
}
```

Lancez-le à côté du programme TypeScript de [Premiers pas](/fr/getting-started/) : avec le même `topic`, ils se saluent.

## Ce qui change par rapport à TypeScript

- **Les événements** arrivent par un canal, `sync.subscribe()`, au lieu de `sync.on`.
- **Les options** portent les mêmes noms, écrits à la façon de Rust : `secret_key`, `allow_peer`, `bootstrap_peers`.
- **`OpStore`** et **`Projection`** sont des traits à écrire pour votre base. `MemoryOpStore` et `MemoryProjection` sont là pour commencer.
- **`MeshSync`** reçoit chaque événement par `mesh.handle(&event).await`.

Il n’y a pas de crate pour Prisma ni pour WebSocket.

## Un exemple complet

[`interop.rs`](https://github.com/streamline-pulse/creeba/blob/main/rust/crates/creeba-iroh/examples/interop.rs) ouvre une session, signe une carte, tient un journal et l’échange avec une application TypeScript. Le dépôt le lance pour vérifier que les deux s’entendent.
