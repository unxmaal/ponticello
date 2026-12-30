use serde::{Deserialize, Serialize};

use crate::hex::sha256_hex;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Photo {
    pub id: String,
    pub name: String,
    pub taken: String,
    pub size: u64,
    pub rev: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Album {
    pub id: String,
    pub name: String,
    pub photos: Vec<Photo>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Photos {
    pub albums: Vec<Album>,
    pub pending: u32,
    pub failed: Vec<String>,
}

pub fn photo_id(
    instance: &str,
    item: &str,
    filename: &str,
    taken: i64,
    width: u32,
    height: u32,
    size: u64,
) -> String {
    let parts = format!("{item}\n{filename}\n{taken}\n{width}\n{height}\n{size}\n");
    format!("ph-{instance}-{}", &sha256_hex(parts.as_bytes())[..16])
}

pub fn photo_path(album: &str, photo: &Photo, clean: &dyn Fn(&str, usize) -> String) -> String {
    let taken = match photo.taken.as_str() {
        "" => "undated",
        taken => taken,
    };
    let stem = photo
        .name
        .rsplit_once('.')
        .map_or(photo.name.as_str(), |(stem, _)| stem);
    let hex = photo.id.rsplit('-').next().unwrap_or_default();
    let short: String = hex.chars().take(8).collect();
    format!(
        "{}/{taken} {} ~{short}.jpg",
        clean(album, 60),
        clean(stem, 80)
    )
}
