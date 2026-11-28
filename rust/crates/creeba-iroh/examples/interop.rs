use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use creeba_core::{CreebaSync, Identity, Map, SyncEvent, Value};
use creeba_iroh::{generate_secret_key, public_key_of, IrohOptions, IrohTransport};
use creeba_mesh::{
    hex_to_bytes, random_cert_id, sign_membership, unix_seconds, Ed25519, MembershipCert,
    MeshJournal, MeshOptions, MeshSync, TrustAnchors, MEMBERSHIPS_KEY,
};
use creeba_oplog::{
    Hlc, MemoryOpStore, MemoryProjection, Op, OpKind, OpLog, OpLogDeps, OpStore, RecordInput,
    StoreError,
};

const TOPIC: &str = "creeba-interop";

fn pattern() -> Vec<u8> {
    (0..=255u8).collect()
}

fn ours() -> Value {
    let mut map = Map::new();
    map.insert("from".into(), "rust".into());
    map.insert("text".into(), "héllo 😀".into());
    map.insert("chunk".into(), Value::Bytes(pattern()));
    Value::Object(map)
}

fn is_theirs(payload: &Value) -> bool {
    payload.get("from").and_then(Value::as_str) == Some("ts")
        && payload.get("text").and_then(Value::as_str) == Some("héllo 😀")
        && payload.get("chunk").and_then(Value::as_bytes) == Some(&pattern()[..])
}

async fn run(mode: &str, arg: Option<&str>) -> Result<(), String> {
    let options = IrohOptions {
        mdns: mode == "mdns",
        service_type: arg.filter(|_| mode == "mdns").unwrap_or("creeba").into(),
        ..IrohOptions::default()
    };
    let transport = IrohTransport::new(options);
    let sync = CreebaSync::new(Arc::new(transport.clone()), Identity::new("rust"), TOPIC);
    let mut events = sync.subscribe();
    let id = sync.start().await.map_err(|e| e.to_string())?;
    println!("ID {id}");
    match mode {
        "listen" => println!("TICKET {}", transport.ticket().unwrap_or_default()),
        "dial" => transport
            .dial_ticket(arg.ok_or("dial needs a ticket")?)
            .await
            .map_err(|e| e.to_string())?,
        "mdns" => {}
        other => return Err(format!("unknown mode {other}")),
    }
    let (mut greeted, mut received) = (false, false);
    let deadline = tokio::time::sleep(Duration::from_secs(45));
    tokio::pin!(deadline);
    while !(greeted && received) {
        tokio::select! {
            _ = &mut deadline => return Err(format!("timed out (greeted={greeted}, received={received})")),
            event = events.recv() => match event {
                Some(SyncEvent::Peer(peer)) if peer.user_id == "ts" => {
                    sync.send(&peer.peer_id, ours());
                    greeted = true;
                }
                Some(SyncEvent::Data { payload, from }) => {
                    if from.is_some_and(|p| p.user_id == "ts") && is_theirs(&payload) {
                        received = true;
                    } else {
                        return Err(format!("unexpected payload {payload:?}"));
                    }
                }
                Some(_) => {}
                None => return Err("the core stopped".into()),
            }
        }
    }
    println!("OK");
    tokio::time::sleep(Duration::from_secs(2)).await;
    sync.destroy();
    Ok(())
}

struct Journal {
    oplog: Arc<OpLog<MemoryOpStore>>,
    projection: Arc<MemoryProjection>,
}

#[async_trait]
impl MeshJournal for Journal {
    async fn list(&self, since: Option<Hlc>) -> Result<Vec<Op>, StoreError> {
        self.oplog.store().list(since).await
    }

    async fn apply(&self, op: &Op) -> Result<bool, StoreError> {
        self.oplog.apply_remote(op, self.projection.as_ref()).await
    }
}

async fn mesh(ticket: &str, org_secret: &str) -> Result<(), String> {
    let org: [u8; 32] = hex_to_bytes(org_secret)?
        .try_into()
        .map_err(|_| "the org key must be 32 bytes")?;
    let node = generate_secret_key();
    let id = public_key_of(&node);
    let now = unix_seconds();
    let membership = sign_membership(
        &org,
        MembershipCert {
            v: 1,
            id: Some(random_cert_id()),
            iss: public_key_of(&org),
            node_public_key: id.clone(),
            user_id: "rust".into(),
            org_ids: vec!["org-a".into()],
            super_peer: false,
            iat: now - 60,
            exp: now + 3_600,
        },
        &Ed25519,
    );
    let mut metadata = Map::new();
    metadata.insert(
        MEMBERSHIPS_KEY.into(),
        Value::from_serialize(&vec![membership]).map_err(|e| e.to_string())?,
    );
    let transport = IrohTransport::new(IrohOptions {
        secret_key: Some(node),
        mdns: false,
        ..IrohOptions::default()
    });
    let sync = CreebaSync::new(
        Arc::new(transport.clone()),
        Identity::new("rust").with_metadata(metadata),
        TOPIC,
    );
    let projection = Arc::new(MemoryProjection::default());
    let slot: Arc<std::sync::OnceLock<MeshSync>> = Arc::new(std::sync::OnceLock::new());
    let (local, hook) = (projection.clone(), slot.clone());
    let oplog = Arc::new(OpLog::new(
        MemoryOpStore::default(),
        id.clone(),
        OpLogDeps {
            new_id: Box::new(random_cert_id),
            now: Box::new(|| unix_seconds() * 1000),
            on_local_op: Some(Box::new(move |op: &Op| {
                if op.kind == OpKind::Upsert {
                    local.upsert_now(&op.entity, &op.entity_id, &op.fields);
                }
                if let Some(mesh) = hook.get() {
                    mesh.on_local_op(op);
                }
            })),
        },
    ));
    let org_public = public_key_of(&org);
    let mut options = MeshOptions::new(
        Arc::new(sync.clone()),
        Arc::new(Journal {
            oplog: oplog.clone(),
            projection: projection.clone(),
        }),
        Arc::new(move || TrustAnchors {
            org_keys: [("org-a".to_string(), org_public.clone())].into(),
            ..TrustAnchors::default()
        }),
        Arc::new(|| vec!["org-a".to_string()]),
    );
    options.catch_up_interval = None;
    let mesh = MeshSync::new(options);
    let _ = slot.set(mesh.clone());
    let mut events = sync.subscribe();
    sync.start().await.map_err(|e| e.to_string())?;
    mesh.start();
    println!("ID {id}");
    let mut fields = creeba_oplog::Fields::new();
    fields.insert("name".into(), "écrit en Rust".into());
    let mut input = RecordInput::upsert("Projects", "from-rust", fields);
    input.org_id = Some("org-a".into());
    oplog.record(input).await.map_err(|e| e.to_string())?;
    transport
        .dial_ticket(ticket)
        .await
        .map_err(|e| e.to_string())?;
    let deadline = tokio::time::sleep(Duration::from_secs(45));
    tokio::pin!(deadline);
    loop {
        let theirs = projection
            .row("Projects", "from-ts")
            .and_then(|row| row.get("name").cloned());
        if theirs.as_ref().and_then(|v| v.as_str()) == Some("écrit en TypeScript") {
            break;
        }
        tokio::select! {
            _ = &mut deadline => return Err(format!("timed out (trusted peers: {})", mesh.peers().len())),
            event = events.recv() => match event {
                Some(event) => { mesh.handle(&event).await; }
                None => return Err("the core stopped".into()),
            }
        }
    }
    println!("OK");
    let linger = tokio::time::sleep(Duration::from_secs(3));
    tokio::pin!(linger);
    loop {
        tokio::select! {
            _ = &mut linger => break,
            Some(event) = events.recv() => { mesh.handle(&event).await; }
        }
    }
    sync.destroy();
    Ok(())
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args.first().map(String::as_str).unwrap_or("listen");
    let outcome = if mode == "mesh" {
        match (args.get(1), args.get(2)) {
            (Some(ticket), Some(org)) => mesh(ticket, org).await,
            _ => Err("mesh needs a ticket and an org secret key".into()),
        }
    } else {
        run(mode, args.get(1).map(String::as_str)).await
    };
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
