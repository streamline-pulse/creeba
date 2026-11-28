use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use creeba_core::{CreebaSync, Identity, Map, SyncEvent, Value};
use creeba_iroh::{IrohOptions, IrohTransport};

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

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args.first().map(String::as_str).unwrap_or("listen");
    match run(mode, args.get(1).map(String::as_str)).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
