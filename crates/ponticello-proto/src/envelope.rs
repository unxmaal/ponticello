use serde::de::DeserializeOwned;
use serde_json::{json, Value};

use crate::wire::ApiError;

pub enum ReplyError {
    Api(ApiError),
    Malformed(String),
}

fn frame(status: &str) -> Value {
    json!({
        "status": status,
        "version": "1.16.1",
        "type": "ponticello",
        "serverVersion": "0.1.0",
        "openSubsonic": true
    })
}

pub fn ok(key: Option<&str>, value: Value) -> Value {
    let mut body = frame("ok");
    if let Some(key) = key {
        body[key] = value;
    }
    json!({ "subsonic-response": body })
}

pub fn failed(code: i32, message: &str) -> Value {
    let mut body = frame("failed");
    body["error"] = json!({ "code": code, "message": message });
    json!({ "subsonic-response": body })
}

pub fn open<T: DeserializeOwned>(body: &[u8], key: Option<&str>) -> Result<T, ReplyError> {
    let bad = |e: &dyn std::fmt::Display| ReplyError::Malformed(e.to_string());
    let root: Value = serde_json::from_slice(body).map_err(|e| bad(&e))?;
    let frame = root
        .get("subsonic-response")
        .ok_or_else(|| ReplyError::Malformed("no frame".to_owned()))?;
    match frame.get("status").and_then(Value::as_str) {
        Some("ok") => {}
        Some("failed") => {
            let error = frame
                .get("error")
                .cloned()
                .ok_or_else(|| ReplyError::Malformed("failed without an error".to_owned()))?;
            let api: ApiError = serde_json::from_value(error).map_err(|e| bad(&e))?;
            return Err(ReplyError::Api(api));
        }
        _ => return Err(ReplyError::Malformed("no status".to_owned())),
    }
    let value = match key {
        Some(key) => frame
            .get(key)
            .cloned()
            .ok_or_else(|| ReplyError::Malformed(format!("no {key}")))?,
        None => Value::Null,
    };
    serde_json::from_value(value).map_err(|e| bad(&e))
}
