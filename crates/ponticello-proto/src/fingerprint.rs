use std::io::{Read, Result, Seek, SeekFrom};

use serde::{Deserialize, Serialize};

use crate::hex::sha256_hex;

/// The most songs asked about in one request.
pub const MAX_FINGERPRINTS: usize = 50;
const PART: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SongPrint {
    pub id: String,
    pub rev: String,
    pub fingerprint: String,
}

/// Of the size and the first and last 64 KB: tags are there, and a whole read would take hours.
pub fn fingerprint(file: &mut (impl Read + Seek), size: u64) -> Result<String> {
    let mut data = size.to_le_bytes().to_vec();
    file.seek(SeekFrom::Start(0))?;
    if size <= 2 * PART {
        file.read_to_end(&mut data)?;
    } else {
        file.by_ref().take(PART).read_to_end(&mut data)?;
        file.seek(SeekFrom::Start(size - PART))?;
        file.take(PART).read_to_end(&mut data)?;
    }
    Ok(sha256_hex(&data))
}
