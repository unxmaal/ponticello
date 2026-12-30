use plist::Value;
use ponticello_bridge::agent::launch_agent;
use std::path::Path;

fn parse(text: &str) -> plist::Dictionary {
    let value: Value = plist::from_bytes(text.as_bytes()).expect("plist parses");
    value.into_dictionary().expect("a dictionary")
}

#[test]
fn it_is_a_plist_with_the_right_values() {
    let program = Path::new("/opt/ponticello/ponticello-bridge");
    let state = Path::new("/opt/ponticello");
    let log = Path::new("/opt/ponticello/bridge.log");
    let dict = parse(&launch_agent(program, state, log));

    assert_eq!(
        dict.get("Label").and_then(Value::as_string),
        Some("local.ponticello.bridge")
    );
    let args: Vec<&str> = dict
        .get("ProgramArguments")
        .and_then(Value::as_array)
        .expect("arguments")
        .iter()
        .filter_map(Value::as_string)
        .collect();
    assert_eq!(
        args,
        vec![
            "/opt/ponticello/ponticello-bridge",
            "serve",
            "--state",
            "/opt/ponticello",
        ]
    );
    assert_eq!(
        dict.get("RunAtLoad").and_then(Value::as_boolean),
        Some(true)
    );
    let keep_alive = dict
        .get("KeepAlive")
        .and_then(Value::as_dictionary)
        .expect("KeepAlive");
    assert_eq!(
        keep_alive.get("SuccessfulExit").and_then(Value::as_boolean),
        Some(false)
    );
    assert_eq!(
        dict.get("StandardOutPath").and_then(Value::as_string),
        Some("/opt/ponticello/bridge.log")
    );
    assert_eq!(
        dict.get("StandardErrorPath").and_then(Value::as_string),
        Some("/opt/ponticello/bridge.log")
    );
}

#[test]
fn odd_characters_survive() {
    let program = Path::new("/Users/a b/&x<y>/ponticello-bridge");
    let config = Path::new("/Users/a b/&x<y>/config.toml");
    let log = Path::new("/Users/a b/&x<y>/bridge.log");
    let dict = parse(&launch_agent(program, config, log));

    let args: Vec<&str> = dict
        .get("ProgramArguments")
        .and_then(Value::as_array)
        .expect("arguments")
        .iter()
        .filter_map(Value::as_string)
        .collect();
    assert_eq!(args[0], "/Users/a b/&x<y>/ponticello-bridge");
    assert_eq!(args[3], "/Users/a b/&x<y>/config.toml");
    assert_eq!(
        dict.get("StandardOutPath").and_then(Value::as_string),
        Some("/Users/a b/&x<y>/bridge.log")
    );
}
