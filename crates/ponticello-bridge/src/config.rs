use serde::Deserialize;
use std::net::SocketAddr;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub instance: String,
    pub listen: String,
    pub names: Vec<String>,
    pub playlists: Vec<String>,
    pub api_key_sha256: String,
    #[serde(default)]
    pub launch_music: bool,
    #[serde(default)]
    pub write_history: bool,
    #[serde(default)]
    pub write_stars: bool,
    #[serde(default)]
    pub photo_albums: Vec<String>,
    pub roots: Vec<RootConfig>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RootConfig {
    pub path: PathBuf,
    pub volume_uuid: String,
}

pub fn parse_config(text: &str) -> Result<Config, String> {
    let c: Config = toml::from_str(text).map_err(|e| e.to_string())?;
    let hex = |s: &str| {
        s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    };
    if c.instance.len() != 8 || !hex(&c.instance) {
        return Err("instance must be 8 lower-case hex digits".to_string());
    }
    let addr: SocketAddr = c
        .listen
        .parse()
        .map_err(|_| "listen must be one address, such as 10.0.0.5:4747".to_string())?;
    if addr.ip().is_unspecified() {
        return Err("listen must not be an unspecified address".to_string());
    }
    if c.playlists.is_empty() {
        return Err("playlists must not be empty".to_string());
    }
    let pid = |s: &str| {
        s.len() == 16
            && s.bytes()
                .all(|b| b.is_ascii_digit() || (b'A'..=b'F').contains(&b))
    };
    if let Some(name) = c.playlists.iter().find(|name| !pid(name)) {
        return Err(format!("playlist {name} must be 16 upper-case hex digits"));
    }
    if c.roots.is_empty() {
        return Err("roots must not be empty".to_string());
    }
    if c.api_key_sha256.len() != 64 || !hex(&c.api_key_sha256) {
        return Err("api_key_sha256 must be 64 lower-case hex digits".to_string());
    }
    for root in &c.roots {
        if !root.path.is_absolute() || root.path.parent().is_none() {
            return Err(format!(
                "root {} must be an absolute folder",
                root.path.display()
            ));
        }
    }
    Ok(c)
}
