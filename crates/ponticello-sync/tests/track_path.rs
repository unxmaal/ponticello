use ponticello_proto::hex::sha256_hex;
use ponticello_sync::model::TrackInfo;
use ponticello_sync::names::track_path;

const ID: &str = "tr-0a1b2c3d-00000000000000AA";
const OTHER: &str = "tr-0a1b2c3d-00000000000000BB";

fn short(id: &str) -> String {
    sha256_hex(id.as_bytes())[..8].to_string()
}

fn base(id: &str) -> TrackInfo {
    TrackInfo {
        id: id.to_string(),
        rev: "1-2".to_string(),
        title: "Song 2".to_string(),
        artist: "Blur".to_string(),
        album: "Blur".to_string(),
        album_artist: "Blur".to_string(),
        track: 2,
        disc: 0,
        seconds: 200,
        size: 1,
        suffix: "mp3".to_string(),
    }
}

#[test]
fn usual_shape() {
    let t = base(ID);
    assert_eq!(
        track_path(&t),
        format!("Music/Blur/Blur/02 Song 2 ~{}.mp3", short(ID))
    );
}

#[test]
fn no_album_artist_uses_the_artist() {
    let mut t = base(ID);
    t.album_artist = String::new();
    t.artist = "Oasis".to_string();
    t.album = "Be Here Now".to_string();
    assert_eq!(
        track_path(&t),
        format!("Music/Oasis/Be Here Now/02 Song 2 ~{}.mp3", short(ID))
    );
}

#[test]
fn no_names_at_all() {
    let t = TrackInfo {
        id: ID.to_string(),
        rev: String::new(),
        title: String::new(),
        artist: String::new(),
        album: String::new(),
        album_artist: String::new(),
        track: 0,
        disc: 0,
        seconds: 0,
        size: 0,
        suffix: "mp3".to_string(),
    };
    assert_eq!(
        track_path(&t),
        format!("Music/Unknown/Unknown/Unknown ~{}.mp3", short(ID))
    );
}

#[test]
fn disc_two_is_in_the_number() {
    let mut t = base(ID);
    t.disc = 2;
    t.track = 3;
    assert_eq!(
        track_path(&t),
        format!("Music/Blur/Blur/2-03 Song 2 ~{}.mp3", short(ID))
    );
    t.disc = 0;
    assert_eq!(
        track_path(&t),
        format!("Music/Blur/Blur/03 Song 2 ~{}.mp3", short(ID))
    );
    t.disc = 1;
    assert_eq!(
        track_path(&t),
        format!("Music/Blur/Blur/03 Song 2 ~{}.mp3", short(ID))
    );
}

#[test]
fn same_title_other_id_differs() {
    assert_ne!(track_path(&base(ID)), track_path(&base(OTHER)));
}

#[test]
fn case_only_differences_do_not_collide() {
    let mut a = base(ID);
    a.title = "abc".to_string();
    let mut b = base(OTHER);
    b.title = "ABC".to_string();
    assert_ne!(track_path(&a).to_lowercase(), track_path(&b).to_lowercase());
}

#[test]
fn never_too_long() {
    let long = "x".repeat(300);
    let t = TrackInfo {
        album_artist: long.clone(),
        album: long.clone(),
        title: long,
        ..base(ID)
    };
    for part in track_path(&t).split('/') {
        assert!(part.len() <= 120, "part too long: {} bytes", part.len());
    }
}

#[test]
fn a_bad_suffix_is_cleaned() {
    let mut t = base(ID);
    t.suffix = "../x".to_string();
    let path = track_path(&t);
    assert_eq!(path.matches('/').count(), 3, "path: {path}");
    assert!(!path.split('/').any(|p| p == ".."), "path: {path}");
}
