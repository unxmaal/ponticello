use ponticello_bridge::library::LibraryError;
use ponticello_bridge::music::parse_facts;
use ponticello_bridge::osa::MusicApp;
use ponticello_rules::facts::TrackFacts;
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Output, Stdio};
use std::time::Duration;

const FACTS: &str = r#"{"pid":["1111111111111111","2222222222222222"],"name":["One","Zwei Ärzte"],"artist":["A","B"],"album":["X","Y"],"albumArtist":["AA",""],"genre":["Pop","Rock"],"kind":["MPEG audio file","AAC audio file"],"year":[1999,0],"seconds":[1.4,2.6],"size":[10,5000000000],"rating":[100,0],"plays":[3,0],"skips":[0,4],"lastPlay":[1700000000,null],"lastSkip":[null,1700000100],"added":[1600000000,1600000001],"favorite":[true,false],"checked":[false,true]}"#;

const COLUMNS: [&str; 18] = [
    "pid",
    "name",
    "artist",
    "album",
    "albumArtist",
    "genre",
    "kind",
    "year",
    "seconds",
    "size",
    "rating",
    "plays",
    "skips",
    "lastPlay",
    "lastSkip",
    "added",
    "favorite",
    "checked",
];

fn id(pid: &str) -> String {
    format!("id-{pid}")
}

fn two_tracks() -> Vec<TrackFacts> {
    let one = TrackFacts {
        id: "id-1111111111111111".to_string(),
        title: "One".to_string(),
        artist: "A".to_string(),
        album: "X".to_string(),
        album_artist: "AA".to_string(),
        genre: "Pop".to_string(),
        kind: "MPEG audio file".to_string(),
        year: 1999,
        seconds: 1,
        size: 10,
        rating: 100,
        plays: 3,
        skips: 0,
        last_play: Some(1_700_000_000),
        last_skip: None,
        added: Some(1_600_000_000),
        favorite: true,
        checked: false,
    };
    let two = TrackFacts {
        id: "id-2222222222222222".to_string(),
        title: "Zwei Ärzte".to_string(),
        artist: "B".to_string(),
        album: "Y".to_string(),
        album_artist: String::new(),
        genre: "Rock".to_string(),
        kind: "AAC audio file".to_string(),
        year: 0,
        seconds: 3,
        size: 5_000_000_000,
        rating: 0,
        plays: 0,
        skips: 4,
        last_play: None,
        last_skip: Some(1_700_000_100),
        added: Some(1_600_000_001),
        favorite: false,
        checked: true,
    };
    vec![one, two]
}

#[test]
fn facts_are_parsed() {
    let dir = tempfile::tempdir().expect("temp dir");
    let program = dir.path().join("osascript");
    let script = format!(
        "#!/bin/sh\nprintf '%s ' \"$@\" > '{}/args'\nprintf '%s\\n' '{FACTS}'\n",
        dir.path().display()
    );
    fs::write(&program, script).expect("script");
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).expect("mode");
    let music = MusicApp {
        program,
        timeout: Duration::from_secs(20),
        launch: false,
    };
    assert_eq!(music.all_facts(&id).expect("facts"), two_tracks());
    let args = fs::read_to_string(dir.path().join("args")).expect("args");
    assert_eq!(args, "-l JavaScript - facts ");
    the_script_reads_every_column_once();
    a_changed_library_is_refused();
}

#[test]
fn no_date_is_none() {
    let text = FACTS
        .replace("[1700000000,null]", "[null,null]")
        .replace("[null,1700000100]", "[null,null]")
        .replace("[1600000000,1600000001]", "[null,null]");
    let tracks = parse_facts(&text, &id).expect("parses");
    assert_eq!(tracks.len(), 2);
    for track in tracks {
        assert_eq!(track.last_play, None);
        assert_eq!(track.last_skip, None);
        assert_eq!(track.added, None);
    }
    a_missing_number_is_zero();
}

// Music.app has tracks with no duration; the bulk read gives null for them.
fn a_missing_number_is_zero() {
    let mut wire: serde_json::Value = serde_json::from_str(FACTS).expect("json");
    for name in ["year", "seconds", "size", "rating", "plays", "skips"] {
        wire[name][0] = serde_json::Value::Null;
    }
    let tracks = parse_facts(&wire.to_string(), &id).expect("parses");
    let one = &tracks[0];
    assert_eq!((one.year, one.seconds, one.size), (0, 0, 0));
    assert_eq!((one.rating, one.plays, one.skips), (0, 0, 0));
    assert_eq!(tracks[1], two_tracks()[1]);
}

#[test]
fn uneven_columns_are_refused() {
    for name in COLUMNS {
        let mut wire: serde_json::Value = serde_json::from_str(FACTS).expect("json");
        wire[name].as_array_mut().expect("column").pop();
        let answer = parse_facts(&wire.to_string(), &id);
        assert!(
            matches!(answer, Err(LibraryError::Failed(_))),
            "{name}: {answer:?}"
        );
    }
}

#[test]
fn a_missing_column_is_refused() {
    for name in COLUMNS {
        let mut wire: serde_json::Value = serde_json::from_str(FACTS).expect("json");
        wire.as_object_mut().expect("object").remove(name);
        match parse_facts(&wire.to_string(), &id) {
            Err(LibraryError::Failed(text)) => {
                assert!(text.contains(&format!("`{name}`")), "{name}: {text}")
            }
            other => panic!("{name}: expected Failed, got {other:?}"),
        }
    }
}

// The real osascript runs music.js, but `Application` is this fake, so Music.app is never touched.
fn in_fake_music(body: &str) -> Output {
    let source = include_str!("../src/music.js");
    let script = format!(
        r#"
const TRACKS = {{
  persistentID: ["1111111111111111", "2222222222222222"],
  name: ["One", "Zwei Ärzte"], artist: ["A", "B"], album: ["X", "Y"], albumArtist: ["AA", ""],
  genre: ["Pop", "Rock"], kind: ["MPEG audio file", "AAC audio file"], year: [1999, 0],
  duration: [1.4, 2.6], size: [10, 5000000000], rating: [100, 0],
  playedCount: [3, 0], skippedCount: [0, 4],
  playedDate: [new Date(1700000000900), null], skippedDate: [null, new Date(1700000100000)],
  dateAdded: [new Date(1600000000000), new Date(1600000001000)],
  favorited: [true, false], enabled: [false, true],
}};
// After the column `trigger` is read, one track is gone and another has come.
function library(trigger, reads) {{
  let changed = false;
  const files = {{ length: 2 }};
  for (const property in TRACKS) {{
    files[property] = () => {{
      reads.push(property);
      const after = changed && property === "persistentID";
      if (property === trigger) changed = true;
      return after ? ["2222222222222222", "3333333333333333"] : TRACKS[property];
    }};
  }}
  return () => ({{ running: () => true, libraryPlaylists: [{{ fileTracks: files }}] }});
}}
function facts(Application) {{
{source}
return run(["facts"]);
}}
function run() {{
{body}
}}
"#
    );
    let mut child = Command::new("/usr/bin/osascript")
        .args(["-l", "JavaScript", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("osascript");
    let mut input = child.stdin.take().expect("stdin");
    input.write_all(script.as_bytes()).expect("script");
    drop(input);
    child.wait_with_output().expect("output")
}

fn the_script_reads_every_column_once() {
    let output = in_fake_music(
        r#"const reads = [];
  const answer = JSON.parse(facts(library(null, reads)));
  return JSON.stringify({ answer, reads });"#,
    );
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{errors}");
    let wire: serde_json::Value = serde_json::from_slice(&output.stdout).expect("json");
    // The first date has 900 ms, which the script cuts off.
    assert_eq!(
        parse_facts(&wire["answer"].to_string(), &id).expect("parses"),
        two_tracks()
    );
    let reads: Vec<&str> = wire["reads"]
        .as_array()
        .expect("reads")
        .iter()
        .filter_map(|read| read.as_str())
        .collect();
    assert_eq!(reads.len(), 19, "{reads:?}");
    assert_eq!(reads.first(), Some(&"persistentID"));
    assert_eq!(reads.last(), Some(&"persistentID"));
}

fn a_changed_library_is_refused() {
    let output = in_fake_music(
        r#"const accepted = [];
  for (const trigger in TRACKS) {
    try {
      facts(library(trigger, []));
      accepted.push(trigger);
    } catch (error) {
      if (error.message !== "PONTICELLO_LIBRARY_CHANGED") throw error;
    }
  }
  return JSON.stringify(accepted);"#,
    );
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{errors}");
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "[]");
}
