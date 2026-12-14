//! Structured JSON-lines service logs on stderr. No secrets, credentials or
//! raw request headers are ever logged.

use std::io::Write;

pub fn event(level: &str, role: &str, msg: &str, fields: serde_json::Value) {
    let mut v = serde_json::json!({
        "ts": crate::util::rfc3339(crate::util::now_unix()),
        "level": level, "role": role, "msg": msg,
    });
    if let (Some(o), Some(f)) = (v.as_object_mut(), fields.as_object()) {
        for (k, val) in f {
            o.insert(k.clone(), val.clone());
        }
    }
    let mut line = serde_json::to_vec(&v).unwrap_or_default();
    line.push(b'\n');
    let _ = std::io::stderr().lock().write_all(&line);
}

pub fn info(role: &str, msg: &str, fields: serde_json::Value) {
    event("info", role, msg, fields)
}

pub fn warn(role: &str, msg: &str, fields: serde_json::Value) {
    event("warn", role, msg, fields)
}

pub fn error(role: &str, msg: &str, fields: serde_json::Value) {
    event("error", role, msg, fields)
}
