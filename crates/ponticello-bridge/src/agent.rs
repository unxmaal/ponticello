use plist::{Dictionary, Value};
use std::path::Path;

pub fn launch_agent(program: &Path, state: &Path, log: &Path) -> String {
    let path = |p: &Path| Value::String(p.to_string_lossy().into_owned());
    let text = |s: &str| Value::String(s.to_string());
    let mut keep_alive = Dictionary::new();
    keep_alive.insert("SuccessfulExit".into(), Value::Boolean(false));
    let mut dict = Dictionary::new();
    dict.insert("Label".into(), text("local.ponticello.bridge"));
    dict.insert(
        "ProgramArguments".into(),
        Value::Array(vec![
            path(program),
            text("serve"),
            text("--state"),
            path(state),
        ]),
    );
    dict.insert("RunAtLoad".into(), Value::Boolean(true));
    dict.insert("KeepAlive".into(), Value::Dictionary(keep_alive));
    dict.insert("StandardOutPath".into(), path(log));
    dict.insert("StandardErrorPath".into(), path(log));
    let mut out = Vec::new();
    let _ = plist::to_writer_xml(&mut out, &Value::Dictionary(dict));
    String::from_utf8_lossy(&out).into_owned()
}
