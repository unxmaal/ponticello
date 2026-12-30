use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Song {
    pub id: String,
    #[serde(default)]
    pub is_dir: bool,
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub display_album_artist: String,
    #[serde(default)]
    pub track: u32,
    #[serde(default)]
    pub disc_number: u32,
    #[serde(default)]
    pub duration: u32,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub suffix: String,
    #[serde(default)]
    pub content_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ponticello_rev: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Absent {
    pub id: String,
    pub title: String,
    pub reason: String,
    pub position: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotInfo {
    pub generation: String,
    pub as_of: i64,
    pub stale: bool,
    #[serde(default)]
    pub held: Vec<Absent>,
    #[serde(default)]
    pub skipped: Vec<Absent>,
    #[serde(default)]
    pub unapplied: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistInfo {
    pub id: String,
    pub name: String,
    pub song_count: u32,
    pub duration: u32,
    pub created: String,
    pub changed: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Playlist {
    #[serde(flatten)]
    pub info: PlaylistInfo,
    #[serde(default)]
    pub entry: Vec<Song>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ponticello: Option<SnapshotInfo>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiError {
    pub code: i32,
    pub message: String,
}
