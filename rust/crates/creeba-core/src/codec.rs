//! Frame codec shared with the TypeScript transports.
//!
//! A frame without bytes is plain UTF-8 JSON. A frame carrying bytes is the
//! binary envelope: `0x01`, u32 JSON length, the JSON with each byte string
//! replaced by `{"$bin": index}`, u32 attachment count, then (u32 length, bytes)
//! per attachment. Integers are big-endian.

use crate::value::{Map, Value};

const MAGIC: u8 = 0x01;
const BIN_KEY: &str = "$bin";

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum CodecError {
    #[error("invalid JSON frame: {0}")]
    Json(String),
    #[error("truncated frame")]
    Truncated,
    #[error("missing frame attachment")]
    MissingAttachment,
}

fn with_markers(value: &Value, blobs: &mut Vec<Vec<u8>>) -> serde_json::Value {
    match value {
        Value::Bytes(bytes) => {
            blobs.push(bytes.clone());
            let mut marker = serde_json::Map::new();
            marker.insert(BIN_KEY.to_string(), (blobs.len() - 1).into());
            serde_json::Value::Object(marker)
        }
        Value::Array(items) => {
            serde_json::Value::Array(items.iter().map(|v| with_markers(v, blobs)).collect())
        }
        Value::Object(map) => serde_json::Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), with_markers(v, blobs)))
                .collect(),
        ),
        other => other.to_json().unwrap_or(serde_json::Value::Null),
    }
}

pub fn encode_frame(value: &Value) -> Vec<u8> {
    let mut blobs = vec![];
    let json = with_markers(value, &mut blobs);
    let head = serde_json::to_vec(&json).expect("a JSON value always serializes");
    if blobs.is_empty() {
        return head;
    }
    let size = 1 + 4 + head.len() + 4 + blobs.iter().map(|b| 4 + b.len()).sum::<usize>();
    let mut out = Vec::with_capacity(size);
    out.push(MAGIC);
    out.extend_from_slice(&(head.len() as u32).to_be_bytes());
    out.extend_from_slice(&head);
    out.extend_from_slice(&(blobs.len() as u32).to_be_bytes());
    for blob in &blobs {
        out.extend_from_slice(&(blob.len() as u32).to_be_bytes());
        out.extend_from_slice(blob);
    }
    out
}

fn read_u32(bytes: &[u8], offset: &mut usize) -> Result<usize, CodecError> {
    let end = offset.checked_add(4).ok_or(CodecError::Truncated)?;
    let chunk = bytes.get(*offset..end).ok_or(CodecError::Truncated)?;
    *offset = end;
    Ok(u32::from_be_bytes(chunk.try_into().expect("four bytes")) as usize)
}

fn parse(bytes: &[u8]) -> Result<serde_json::Value, CodecError> {
    serde_json::from_slice(bytes).map_err(|e| CodecError::Json(e.to_string()))
}

fn attachment_index(map: &serde_json::Map<String, serde_json::Value>) -> Option<f64> {
    if map.len() != 1 {
        return None;
    }
    map.get(BIN_KEY).and_then(serde_json::Value::as_f64)
}

fn revive(value: serde_json::Value, blobs: &[Vec<u8>]) -> Result<Value, CodecError> {
    Ok(match value {
        serde_json::Value::Array(items) => Value::Array(
            items
                .into_iter()
                .map(|v| revive(v, blobs))
                .collect::<Result<_, _>>()?,
        ),
        serde_json::Value::Object(map) => {
            if let Some(index) = attachment_index(&map) {
                let blob = (index >= 0.0 && index.fract() == 0.0)
                    .then(|| blobs.get(index as usize))
                    .flatten()
                    .ok_or(CodecError::MissingAttachment)?;
                return Ok(Value::Bytes(blob.clone()));
            }
            Value::Object(
                map.into_iter()
                    .map(|(k, v)| revive(v, blobs).map(|v| (k, v)))
                    .collect::<Result<Map, _>>()?,
            )
        }
        other => Value::from_json(other),
    })
}

pub fn decode_frame(bytes: &[u8]) -> Result<Value, CodecError> {
    if bytes.first() != Some(&MAGIC) {
        return parse(bytes).map(Value::from_json);
    }
    let mut offset = 1;
    let head_len = read_u32(bytes, &mut offset)?;
    let head_end = offset.checked_add(head_len).ok_or(CodecError::Truncated)?;
    let head = bytes.get(offset..head_end).ok_or(CodecError::Truncated)?;
    let json = parse(head)?;
    offset = head_end;
    let count = read_u32(bytes, &mut offset)?;
    let mut blobs = Vec::with_capacity(count.min(1024));
    for _ in 0..count {
        let len = read_u32(bytes, &mut offset)?;
        let end = offset.checked_add(len).ok_or(CodecError::Truncated)?;
        blobs.push(
            bytes
                .get(offset..end)
                .ok_or(CodecError::Truncated)?
                .to_vec(),
        );
        offset = end;
    }
    revive(json, &blobs)
}
