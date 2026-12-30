use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pairing {
    pub version: u32,
    pub instance: String,
    pub urls: Vec<String>,
    pub ca_pem: String,
    pub api_key: String,
    pub playlists: Vec<String>,
}

pub fn new_key() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    Ok(ponticello_proto::hex::hex(&bytes))
}

// An IPv6 address needs brackets in a URL.
pub fn urls(names: &[String], port: u16) -> Vec<String> {
    names
        .iter()
        .map(|name| {
            if name.contains(':') {
                format!("https://[{name}]:{port}")
            } else {
                format!("https://{name}:{port}")
            }
        })
        .collect()
}
