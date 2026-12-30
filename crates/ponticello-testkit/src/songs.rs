use std::fs;
use std::io;
use std::path::Path;

use ponticello_bridge::library::RawTrack;

const SONGS: usize = 30;
// About 100 KB and 5 MB, in frames of 417 bytes.
const SHORTEST: usize = 240;
const LONGEST: usize = 12_000;
// MPEG 1 layer III, 128 kbit/s, 44.1 kHz, stereo; a body of zeros is silence.
const HEADER: [u8; 4] = [0xFF, 0xFB, 0x90, 0x04];
const FRAME: usize = 417;

const ALBUMS: [(&str, &str); 6] = [
    ("The Tin Orchard", "Lanterns at Noon"),
    ("Marla Quint", "Paper Harbour"),
    ("Slow Ferry", "Low Tide Almanac"),
    ("The Velvet Abacus", "Counting Sparrows"),
    ("Odd Meridian", "North of Nowhere"),
    ("Juniper Static", "Glass Weather"),
];
const TITLES: [&str; SONGS] = [
    "Copper Kettle",
    "Second Staircase",
    "A Map of Clouds",
    "Borrowed Umbrella",
    "Quiet Machinery",
    "Salt on the Sill",
    "The Ninth Lamp",
    "Orange Peel Road",
    "Weathervane",
    "Nobody's Bicycle",
    "Field of Spoons",
    "Harbour Bell",
    "Moth and Matchbox",
    "Seven Blue Doors",
    "Late Signal",
    "Pocket Lighthouse",
    "The Clockmaker's Lunch",
    "Winter Plums",
    "Soft Gravel",
    "Kite Without String",
    "Hollow Radio",
    "Ladder to the Loft",
    "Green Bottle Morning",
    "Sleeping Tramline",
    "Chalk River",
    "Two Small Anchors",
    "Lemon Curtain",
    "Drowsy Compass",
    "Tin Sparrow",
    "Last Tram to Elsewhere",
];

fn frame(name: &str, text: &str) -> Vec<u8> {
    // The names here are ASCII, which Latin-1 writes the same way.
    let length = (text.len() as u32 + 1).to_be_bytes();
    let mut out = name.as_bytes().to_vec();
    out.extend_from_slice(&length);
    out.extend_from_slice(&[0, 0, 0]);
    out.extend_from_slice(text.as_bytes());
    out
}

fn tag(title: &str, artist: &str, album: &str, track: u32) -> Vec<u8> {
    let frames = [
        frame("TIT2", title),
        frame("TPE1", artist),
        frame("TALB", album),
        frame("TRCK", &track.to_string()),
    ]
    .concat();
    let mut out = b"ID3\x03\x00\x00".to_vec();
    let size = frames.len();
    out.extend([21, 14, 7, 0].map(|shift| (size >> shift & 0x7F) as u8));
    out.extend(frames);
    out
}

pub fn make(folder: &Path) -> io::Result<Vec<RawTrack>> {
    let mut tracks = Vec::with_capacity(SONGS);
    for (index, title) in TITLES.iter().enumerate() {
        let (artist, album) = ALBUMS[index / 5];
        let number = (index % 5) as u32 + 1;
        // Cubed, so that most songs are small and a whole sync stays quick.
        let count = SHORTEST + (LONGEST - SHORTEST) * index.pow(3) / (SONGS - 1).pow(3);
        let mut bytes = tag(title, artist, album, number);
        for _ in 0..count {
            let end = bytes.len() + FRAME;
            bytes.extend_from_slice(&HEADER);
            bytes.resize(end, 0);
        }
        let path = folder.join(format!("{index:02}.mp3"));
        fs::write(&path, &bytes)?;
        tracks.push(RawTrack {
            pid: format!("{:016X}", index + 1),
            name: (*title).to_owned(),
            artist: artist.to_owned(),
            album: album.to_owned(),
            album_artist: artist.to_owned(),
            track: number,
            disc: 1,
            seconds: count as f64 * 1152.0 / 44_100.0,
            size: bytes.len() as u64,
            kind: "MPEG audio file".to_owned(),
            class: "fileTrack".to_owned(),
            location: Some(path.to_string_lossy().into_owned()),
        });
    }
    Ok(tracks)
}
