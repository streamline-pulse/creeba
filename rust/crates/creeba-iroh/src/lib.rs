//! Creeba transport over iroh, wire-compatible with `@streamline-pulse/creeba-iroh-mdns`:
//! one bi-stream per peer opened by the dialer, frames prefixed by a big-endian
//! u32 length, and an mDNS service `_<type>._udp` whose TXT record carries
//! `id`, `userId`, `room` and the endpoint `ticket`. Only the lower node id
//! dials a discovered peer, so two peers never race two connections.

use std::collections::{HashMap, HashSet};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use async_trait::async_trait;
use creeba_core::{
    decode_frame, Emitter, Identity, PeerId, SyncTransport, TransportError, TransportEvent,
    WireFrame,
};
use iroh::endpoint::{presets, Connection, RecvStream, SendStream, VarInt};
use iroh::{Endpoint, EndpointAddr, PublicKey, SecretKey, Signature};
use iroh_tickets::endpoint::EndpointTicket;
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

pub const DEFAULT_PROTOCOL: &str = "creeba/0";
pub const DEFAULT_SERVICE_TYPE: &str = "creeba";
pub const DEFAULT_SERVICE_NAME_PREFIX: &str = "creeba";
pub const DEFAULT_MAX_FRAME_SIZE: usize = 16 * 1024 * 1024;
const SERVICE_PORT: u16 = 49737;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Network {
    #[default]
    N0,
    N0WithoutRelay,
    LocalOnly,
}

pub type AllowPeer = Arc<dyn Fn(&str) -> bool + Send + Sync>;

#[derive(Clone)]
pub struct IrohOptions {
    pub protocol: String,
    pub service_type: String,
    pub service_name_prefix: String,
    pub secret_key: Option<[u8; 32]>,
    pub max_frame_size: usize,
    pub allow_peer: Option<AllowPeer>,
    pub bootstrap_peers: Vec<String>,
    pub bootstrap_interval: Duration,
    pub mdns: bool,
    pub network: Network,
}

impl Default for IrohOptions {
    fn default() -> Self {
        Self {
            protocol: DEFAULT_PROTOCOL.into(),
            service_type: DEFAULT_SERVICE_TYPE.into(),
            service_name_prefix: DEFAULT_SERVICE_NAME_PREFIX.into(),
            secret_key: None,
            max_frame_size: DEFAULT_MAX_FRAME_SIZE,
            allow_peer: None,
            bootstrap_peers: vec![],
            bootstrap_interval: Duration::from_secs(5),
            mdns: true,
            network: Network::N0,
        }
    }
}

pub fn generate_secret_key() -> [u8; 32] {
    SecretKey::generate().to_bytes()
}

pub fn public_key_of(secret_key: &[u8; 32]) -> String {
    SecretKey::from_bytes(secret_key).public().to_string()
}

pub fn sign(secret_key: &[u8; 32], message: &[u8]) -> [u8; 64] {
    SecretKey::from_bytes(secret_key).sign(message).to_bytes()
}

pub fn verify(peer_id: &str, message: &[u8], signature: &[u8; 64]) -> bool {
    PublicKey::from_str(peer_id).is_ok_and(|key| {
        key.verify(message, &Signature::from_bytes(signature))
            .is_ok()
    })
}

pub fn frame_bytes(frame: &WireFrame) -> Vec<u8> {
    let body = frame.encode();
    let mut out = Vec::with_capacity(4 + body.len());
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(&body);
    out
}

struct PeerConn {
    conn: Connection,
    id: usize,
    writer: mpsc::UnboundedSender<Vec<u8>>,
}

struct Inner {
    options: IrohOptions,
    alpn: Vec<u8>,
    endpoint: OnceLock<Endpoint>,
    starting: tokio::sync::Mutex<()>,
    public_key: OnceLock<String>,
    connections: Mutex<HashMap<PeerId, PeerConn>>,
    dialing: Mutex<HashSet<PeerId>>,
    identity: Mutex<Identity>,
    room: Mutex<Option<String>>,
    published: Mutex<Option<String>>,
    mdns: Mutex<Option<ServiceDaemon>>,
    browsing: AtomicBool,
    destroyed: AtomicBool,
    tasks: Mutex<Vec<JoinHandle<()>>>,
    events: Emitter<TransportEvent>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl Inner {
    fn destroyed(&self) -> bool {
        self.destroyed.load(Ordering::SeqCst)
    }

    fn public_key(&self) -> &str {
        self.public_key
            .get()
            .map(String::as_str)
            .unwrap_or_default()
    }

    fn spawn(self: &Arc<Self>, task: impl std::future::Future<Output = ()> + Send + 'static) {
        let mut tasks = lock(&self.tasks);
        tasks.retain(|t| !t.is_finished());
        tasks.push(tokio::spawn(task));
    }

    fn ticket(&self) -> Option<String> {
        self.endpoint
            .get()
            .map(|e| EndpointTicket::new(e.addr()).to_string())
    }

    fn remove_peer(&self, peer: &str, id: usize) {
        let removed = {
            let mut connections = lock(&self.connections);
            match connections.get(peer) {
                Some(pc) if pc.id == id => connections.remove(peer).is_some(),
                _ => false,
            }
        };
        if removed {
            self.events
                .emit(TransportEvent::PeerClose(peer.to_string()));
        }
    }

    fn write(&self, peer: &str, frame: &WireFrame) {
        if let Some(pc) = lock(&self.connections).get(peer) {
            let _ = pc.writer.send(frame_bytes(frame));
        }
    }

    async fn attach(self: &Arc<Self>, conn: Connection, dialer: bool) {
        let peer = conn.remote_id().to_string();
        lock(&self.dialing).remove(&peer);
        if self
            .options
            .allow_peer
            .as_ref()
            .is_some_and(|allow| !allow(&peer))
        {
            conn.close(VarInt::from_u32(0), b"denied");
            return;
        }
        let taken = |inner: &Inner| {
            peer == inner.public_key() || lock(&inner.connections).contains_key(&peer)
        };
        if taken(self) {
            conn.close(VarInt::from_u32(0), b"dup");
            return;
        }
        let streams = if dialer {
            conn.open_bi().await
        } else {
            conn.accept_bi().await
        };
        let Ok((send, recv)) = streams else {
            return;
        };
        let id = conn.stable_id();
        let (writer, queue) = mpsc::unbounded_channel();
        {
            let mut connections = lock(&self.connections);
            if self.destroyed() || peer == self.public_key() || connections.contains_key(&peer) {
                drop(connections);
                conn.close(VarInt::from_u32(0), b"dup");
                return;
            }
            connections.insert(
                peer.clone(),
                PeerConn {
                    conn: conn.clone(),
                    id,
                    writer,
                },
            );
        }
        self.spawn(write_loop(send, queue));
        let reader = self.clone();
        let reading = peer.clone();
        self.spawn(async move {
            reader.read_loop(&reading, id, recv).await;
            reader.remove_peer(&reading, id);
        });
        let watcher = self.clone();
        let watched = peer.clone();
        self.spawn(async move {
            conn.closed().await;
            watcher.remove_peer(&watched, id);
        });
        self.events.emit(TransportEvent::PeerOpen(peer));
    }

    async fn read_loop(&self, peer: &str, id: usize, mut recv: RecvStream) {
        let mut buf: Vec<u8> = Vec::new();
        let mut chunk = vec![0u8; 65536];
        loop {
            let read = match recv.read(&mut chunk).await {
                Ok(Some(n)) if n > 0 => n,
                _ => return,
            };
            buf.extend_from_slice(&chunk[..read]);
            while buf.len() >= 4 {
                let len = u32::from_be_bytes(buf[..4].try_into().expect("four bytes")) as usize;
                if len > self.options.max_frame_size {
                    tracing::debug!(peer, len, "frame too large, dropping the peer");
                    if let Some(pc) = lock(&self.connections).get(peer) {
                        pc.conn.close(VarInt::from_u32(0), b"frame-too-large");
                    }
                    self.remove_peer(peer, id);
                    return;
                }
                if buf.len() < 4 + len {
                    break;
                }
                let body: Vec<u8> = buf.drain(..4 + len).skip(4).collect();
                if let Ok(Some(frame)) = decode_frame(&body).map(WireFrame::from_value) {
                    self.events
                        .emit(TransportEvent::Frame(peer.to_string(), frame));
                }
            }
        }
    }

    async fn dial(self: &Arc<Self>, addr: EndpointAddr) -> Result<(), TransportError> {
        let endpoint = self
            .endpoint
            .get()
            .ok_or_else(|| TransportError("the transport is not started".into()))?;
        let conn = endpoint
            .connect(addr, &self.alpn)
            .await
            .map_err(|e| TransportError(e.to_string()))?;
        self.attach(conn, true).await;
        Ok(())
    }

    fn service_type(&self) -> String {
        format!("_{}._udp.local.", self.options.service_type)
    }

    fn service_name(&self) -> String {
        let id: String = self.public_key().chars().take(16).collect();
        format!("{}-{id}", self.options.service_name_prefix)
    }

    fn daemon(&self) -> Option<ServiceDaemon> {
        let mut mdns = lock(&self.mdns);
        if mdns.is_none() {
            match ServiceDaemon::new() {
                Ok(daemon) => *mdns = Some(daemon),
                Err(e) => {
                    self.events.emit(TransportEvent::Error(e.to_string()));
                    return None;
                }
            }
        }
        mdns.clone()
    }

    fn publish(&self) {
        if !self.options.mdns || self.destroyed() {
            return;
        }
        let (Some(room), Some(ticket)) = (lock(&self.room).clone(), self.ticket()) else {
            return;
        };
        let Some(daemon) = self.daemon() else {
            return;
        };
        if let Some(previous) = lock(&self.published).take() {
            let _ = daemon.unregister(&previous);
        }
        let name = self.service_name();
        let user_id = lock(&self.identity).user_id.clone();
        let properties = [
            ("id", self.public_key().to_string()),
            ("userId", user_id),
            ("room", room),
            ("ticket", ticket),
        ];
        let info = ServiceInfo::new(
            &self.service_type(),
            &name,
            &format!("{name}.local."),
            "",
            SERVICE_PORT,
            &properties[..],
        )
        .map(ServiceInfo::enable_addr_auto);
        match info {
            Ok(info) => {
                let fullname = info.get_fullname().to_string();
                match daemon.register(info) {
                    Ok(()) => *lock(&self.published) = Some(fullname),
                    Err(e) => self.events.emit(TransportEvent::Error(e.to_string())),
                }
            }
            Err(e) => self.events.emit(TransportEvent::Error(e.to_string())),
        }
    }

    fn discover(self: &Arc<Self>) {
        if !self.options.mdns || self.browsing.swap(true, Ordering::SeqCst) {
            return;
        }
        let Some(daemon) = self.daemon() else {
            return;
        };
        let events = match daemon.browse(&self.service_type()) {
            Ok(events) => events,
            Err(e) => {
                self.events.emit(TransportEvent::Error(e.to_string()));
                return;
            }
        };
        let inner = self.clone();
        self.spawn(async move {
            while let Ok(event) = events.recv_async().await {
                let ServiceEvent::ServiceResolved(service) = event else {
                    continue;
                };
                let id = service.get_property_val_str("id").unwrap_or_default();
                let ticket = service.get_property_val_str("ticket").unwrap_or_default();
                let room = service.get_property_val_str("room").unwrap_or_default();
                if id.is_empty() || ticket.is_empty() || id == inner.public_key() {
                    continue;
                }
                if lock(&inner.room).as_deref() != Some(room) {
                    continue;
                }
                if lock(&inner.connections).contains_key(id) || lock(&inner.dialing).contains(id) {
                    continue;
                }
                if inner.public_key() >= id {
                    continue;
                }
                let Ok(ticket) = EndpointTicket::from_str(ticket) else {
                    continue;
                };
                lock(&inner.dialing).insert(id.to_string());
                let dialer = inner.clone();
                let target = id.to_string();
                tokio::spawn(async move {
                    if dialer.dial(ticket.endpoint_addr().clone()).await.is_err() {
                        lock(&dialer.dialing).remove(&target);
                    }
                });
            }
        });
    }

    fn maintain_bootstrap(self: &Arc<Self>) {
        if self.destroyed() {
            return;
        }
        for peer in &self.options.bootstrap_peers {
            if peer == self.public_key()
                || lock(&self.connections).contains_key(peer)
                || !lock(&self.dialing).insert(peer.clone())
            {
                continue;
            }
            let Ok(key) = PublicKey::from_str(peer) else {
                lock(&self.dialing).remove(peer);
                continue;
            };
            let dialer = self.clone();
            let target = peer.clone();
            tokio::spawn(async move {
                let _ = dialer.dial(EndpointAddr::new(key)).await;
                lock(&dialer.dialing).remove(&target);
            });
        }
    }
}

async fn write_loop(mut send: SendStream, mut queue: mpsc::UnboundedReceiver<Vec<u8>>) {
    while let Some(bytes) = queue.recv().await {
        if let Err(e) = send.write_all(&bytes).await {
            tracing::debug!(error = %e, "write failed");
            return;
        }
    }
}

#[derive(Clone)]
pub struct IrohTransport {
    inner: Arc<Inner>,
}

impl IrohTransport {
    pub fn new(options: IrohOptions) -> Self {
        let alpn = options.protocol.as_bytes().to_vec();
        Self {
            inner: Arc::new(Inner {
                options,
                alpn,
                endpoint: OnceLock::new(),
                starting: tokio::sync::Mutex::new(()),
                public_key: OnceLock::new(),
                connections: Mutex::new(HashMap::new()),
                dialing: Mutex::new(HashSet::new()),
                identity: Mutex::new(Identity::default()),
                room: Mutex::new(None),
                published: Mutex::new(None),
                mdns: Mutex::new(None),
                browsing: AtomicBool::new(false),
                destroyed: AtomicBool::new(false),
                tasks: Mutex::new(vec![]),
                events: Emitter::default(),
            }),
        }
    }

    pub fn node_id(&self) -> Option<String> {
        self.inner.public_key.get().cloned()
    }

    pub fn ticket(&self) -> Option<String> {
        self.inner.ticket()
    }

    pub fn peers(&self) -> Vec<PeerId> {
        let mut peers: Vec<PeerId> = lock(&self.inner.connections).keys().cloned().collect();
        peers.sort();
        peers
    }

    pub async fn dial_ticket(&self, ticket: &str) -> Result<(), TransportError> {
        let ticket = EndpointTicket::from_str(ticket).map_err(|e| TransportError(e.to_string()))?;
        self.inner.dial(ticket.endpoint_addr().clone()).await
    }

    pub async fn dial_id(&self, peer: &str) -> Result<(), TransportError> {
        let key = PublicKey::from_str(peer).map_err(|e| TransportError(e.to_string()))?;
        self.inner.dial(EndpointAddr::new(key)).await
    }
}

#[async_trait]
impl SyncTransport for IrohTransport {
    async fn start(&self) -> Result<String, TransportError> {
        let inner = &self.inner;
        let _starting = inner.starting.lock().await;
        if let Some(id) = inner.public_key.get() {
            return Ok(id.clone());
        }
        let alpns = vec![inner.alpn.clone()];
        let builder = match inner.options.network {
            Network::N0 => Endpoint::builder(presets::N0),
            Network::N0WithoutRelay => Endpoint::builder(presets::N0DisableRelay),
            Network::LocalOnly => Endpoint::builder(presets::Minimal),
        };
        let mut builder = builder.alpns(alpns);
        if let Some(secret) = &inner.options.secret_key {
            builder = builder.secret_key(SecretKey::from_bytes(secret));
        }
        let endpoint = builder
            .bind()
            .await
            .map_err(|e| TransportError(e.to_string()))?;
        let id = endpoint.id().to_string();
        let _ = inner.public_key.set(id.clone());
        let _ = inner.endpoint.set(endpoint.clone());

        let acceptor = inner.clone();
        inner.spawn(async move {
            while let Some(incoming) = endpoint.accept().await {
                if acceptor.destroyed() {
                    return;
                }
                let attach = acceptor.clone();
                tokio::spawn(async move {
                    if let Ok(conn) = incoming.await {
                        attach.attach(conn, false).await;
                    }
                });
            }
        });

        if !inner.options.bootstrap_peers.is_empty() {
            let keeper = inner.clone();
            let every = inner.options.bootstrap_interval;
            inner.spawn(async move {
                let mut ticks = tokio::time::interval(every);
                loop {
                    ticks.tick().await;
                    keeper.maintain_bootstrap();
                }
            });
        }
        Ok(id)
    }

    fn join(&self, topic: &str) {
        *lock(&self.inner.room) = Some(topic.to_string());
        self.inner.publish();
        self.inner.discover();
    }

    fn set_identity(&self, identity: &Identity) {
        *lock(&self.inner.identity) = identity.clone();
        if lock(&self.inner.room).is_some() {
            self.inner.publish();
        }
    }

    fn send(&self, peer: &str, frame: WireFrame) {
        self.inner.write(peer, &frame);
    }

    fn broadcast(&self, frame: WireFrame) {
        let bytes = frame_bytes(&frame);
        for pc in lock(&self.inner.connections).values() {
            let _ = pc.writer.send(bytes.clone());
        }
    }

    fn destroy(&self) {
        let inner = &self.inner;
        if inner.destroyed.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Some(daemon) = lock(&inner.mdns).take() {
            if let Some(fullname) = lock(&inner.published).take() {
                let _ = daemon.unregister(&fullname);
            }
            let _ = daemon.shutdown();
        }
        for pc in lock(&inner.connections).drain().map(|(_, pc)| pc) {
            pc.conn.close(VarInt::from_u32(0), b"bye");
        }
        for task in lock(&inner.tasks).drain(..) {
            task.abort();
        }
        if let Some(endpoint) = inner.endpoint.get().cloned() {
            tokio::spawn(async move { endpoint.close().await });
        }
    }

    fn subscribe(&self) -> mpsc::UnboundedReceiver<TransportEvent> {
        self.inner.events.subscribe()
    }
}
