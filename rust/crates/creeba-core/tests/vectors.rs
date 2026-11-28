use creeba_core::{decode_frame, encode_frame, Value, WireFrame};

const VECTORS: &str = include_str!("../../../interop/vectors.json");

fn from_hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn untag(value: &serde_json::Value) -> Value {
    match value {
        serde_json::Value::Object(map) if map.len() == 1 && map.contains_key("$hex") => {
            Value::Bytes(from_hex(map["$hex"].as_str().unwrap()))
        }
        serde_json::Value::Object(map) => {
            Value::Object(map.iter().map(|(k, v)| (k.clone(), untag(v))).collect())
        }
        serde_json::Value::Array(items) => Value::Array(items.iter().map(untag).collect()),
        other => Value::from_json(other.clone()),
    }
}

fn cases() -> Vec<serde_json::Value> {
    let vectors: serde_json::Value = serde_json::from_str(VECTORS).unwrap();
    assert_eq!(vectors["contract"], "creeba wire 1");
    vectors["codec"].as_array().unwrap().clone()
}

#[test]
fn frames_are_encoded_byte_for_byte_like_the_typescript_peers() {
    for case in cases() {
        let value = untag(&case["value"]);
        let expected = case["frame"].as_str().unwrap();
        assert_eq!(to_hex(&encode_frame(&value)), expected, "{}", case["name"]);
    }
}

#[test]
fn frames_of_the_typescript_peers_decode_to_the_same_value() {
    for case in cases() {
        let bytes = from_hex(case["frame"].as_str().unwrap());
        assert_eq!(
            decode_frame(&bytes).unwrap(),
            untag(&case["value"]),
            "{}",
            case["name"]
        );
    }
}

#[test]
fn hello_and_data_frames_follow_the_wire_shape() {
    for case in cases() {
        let value = untag(&case["value"]);
        let Some(frame) = WireFrame::from_value(value.clone()) else {
            continue;
        };
        assert_eq!(frame.to_value(), value, "{}", case["name"]);
        assert_eq!(
            to_hex(&frame.encode()),
            case["frame"].as_str().unwrap(),
            "{}",
            case["name"]
        );
    }
}
