use async_trait::async_trait;
use tokio::sync::mpsc;

use crate::types::{Identity, PeerId, WireFrame};

#[derive(Debug, Clone, PartialEq)]
pub enum TransportEvent {
    PeerOpen(PeerId),
    PeerClose(PeerId),
    Frame(PeerId, WireFrame),
    Error(String),
}

#[derive(Debug, Clone, thiserror::Error, PartialEq)]
#[error("{0}")]
pub struct TransportError(pub String);

#[async_trait]
pub trait SyncTransport: Send + Sync {
    async fn start(&self) -> Result<String, TransportError>;
    fn join(&self, topic: &str);
    fn set_identity(&self, identity: &Identity);
    fn send(&self, peer: &str, frame: WireFrame);
    fn broadcast(&self, frame: WireFrame);
    fn destroy(&self);
    fn subscribe(&self) -> mpsc::UnboundedReceiver<TransportEvent>;
}
