use crate::value::{Map, Value};

pub type PeerId = String;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Identity {
    pub user_id: String,
    pub metadata: Option<Map>,
}

impl Identity {
    pub fn new(user_id: impl Into<String>) -> Self {
        Self {
            user_id: user_id.into(),
            metadata: None,
        }
    }

    pub fn with_metadata(mut self, metadata: Map) -> Self {
        self.metadata = Some(metadata);
        self
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Peer {
    pub peer_id: PeerId,
    pub user_id: String,
    pub metadata: Option<Map>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Status {
    pub ready: bool,
    pub public_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum WireFrame {
    Hello {
        user_id: String,
        metadata: Option<Map>,
    },
    Data {
        payload: Value,
    },
}

impl WireFrame {
    pub fn hello(identity: &Identity) -> Self {
        WireFrame::Hello {
            user_id: identity.user_id.clone(),
            metadata: identity.metadata.clone(),
        }
    }

    pub fn data(payload: impl Into<Value>) -> Self {
        WireFrame::Data {
            payload: payload.into(),
        }
    }

    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        match self {
            WireFrame::Hello { user_id, metadata } => {
                map.insert("kind".into(), "hello".into());
                map.insert("userId".into(), user_id.clone().into());
                if let Some(metadata) = metadata {
                    map.insert("metadata".into(), Value::Object(metadata.clone()));
                }
            }
            WireFrame::Data { payload } => {
                map.insert("kind".into(), "data".into());
                map.insert("payload".into(), payload.clone());
            }
        }
        Value::Object(map)
    }

    /// `None` for a frame of another kind, which peers ignore.
    pub fn from_value(value: Value) -> Option<Self> {
        let Value::Object(mut map) = value else {
            return None;
        };
        match map.get("kind").and_then(Value::as_str)? {
            "hello" => {
                let user_id = map.get("userId").and_then(Value::as_str)?.to_string();
                let metadata = match map.shift_remove("metadata") {
                    Some(Value::Object(metadata)) => Some(metadata),
                    _ => None,
                };
                Some(WireFrame::Hello { user_id, metadata })
            }
            "data" => Some(WireFrame::Data {
                payload: map.shift_remove("payload").unwrap_or(Value::Null),
            }),
            _ => None,
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        crate::codec::encode_frame(&self.to_value())
    }

    pub fn decode(bytes: &[u8]) -> Result<Option<Self>, crate::codec::CodecError> {
        crate::codec::decode_frame(bytes).map(WireFrame::from_value)
    }
}
