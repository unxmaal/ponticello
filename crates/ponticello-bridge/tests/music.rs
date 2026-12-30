use ponticello_bridge::library::LibraryError;
use ponticello_bridge::music::{error_from_stderr, parse_list, parse_playlist};

const LIST: &str = r#"[["AAAAAAAAAAAAAAAA","Y2 Sync"],["BBBBBBBBBBBBBBBB","Ärzte"]]"#;

const PLAYLIST: &str = r#"{"pid":"AAAAAAAAAAAAAAAA","name":"Y2 Sync","tracks":{"pid":["1111111111111111","2222222222222222"],"name":["One","Two"],"artist":["A","B"],"album":["X","Y"],"albumArtist":["","B"],"track":[1,2],"disc":[1,1],"seconds":[1.5,2.5],"size":[10,20],"kind":["MPEG audio file","MPEG audio file"],"class":["fileTrack","sharedTrack"]},"files":{"1111111111111111":"/m/one.mp3"}}"#;

// Two members with the same pid, both with a location.
fn repeated() -> String {
    r#"{"pid":"AAAAAAAAAAAAAAAA","name":"Y2 Sync","tracks":{"pid":["1111111111111111","1111111111111111"],"name":["One","One"],"artist":["A","A"],"album":["X","X"],"albumArtist":["","" ],"track":[1,1],"disc":[1,1],"seconds":[1.5,1.5],"size":[10,10],"kind":["MPEG audio file","MPEG audio file"],"class":["fileTrack","fileTrack"]},"files":{"1111111111111111":"/m/one.mp3"}}"#.to_string()
}

#[test]
fn list_parses() {
    let pairs = parse_list(LIST).expect("parses");
    assert_eq!(
        pairs,
        vec![
            ("AAAAAAAAAAAAAAAA".to_string(), "Y2 Sync".to_string()),
            ("BBBBBBBBBBBBBBBB".to_string(), "Ärzte".to_string()),
        ]
    );
}

#[test]
fn playlist_joins_locations_by_pid() {
    let p = parse_playlist(PLAYLIST).expect("parses");
    assert_eq!(p.tracks.len(), 2);
    assert_eq!(p.tracks[0].pid, "1111111111111111");
    assert_eq!(p.tracks[0].location, Some("/m/one.mp3".to_string()));
    assert_eq!(p.tracks[1].pid, "2222222222222222");
    assert_eq!(p.tracks[1].location, None);
}

#[test]
fn repeated_members_stay() {
    let p = parse_playlist(&repeated()).expect("parses");
    assert_eq!(p.tracks.len(), 2);
    assert_eq!(p.tracks[0].location, Some("/m/one.mp3".to_string()));
    assert_eq!(p.tracks[1].location, Some("/m/one.mp3".to_string()));
}

#[test]
fn a_null_location_is_none() {
    let text = PLAYLIST.replace(
        r#""files":{"1111111111111111":"/m/one.mp3"}"#,
        r#""files":{"1111111111111111":null}"#,
    );
    let p = parse_playlist(&text).expect("parses");
    assert_eq!(p.tracks[0].location, None);
}

#[test]
fn uneven_columns_are_refused() {
    let text = PLAYLIST.replace(r#""name":["One","Two"]"#, r#""name":["One"]"#);
    assert!(matches!(
        parse_playlist(&text),
        Err(LibraryError::Failed(_))
    ));
}

#[test]
fn not_json_is_failed() {
    assert!(matches!(
        parse_playlist("oops"),
        Err(LibraryError::Failed(_))
    ));
}

#[test]
fn stderr_1743_is_not_allowed() {
    let e = error_from_stderr("execution error: Not authorized. (-1743)", "AB");
    assert_eq!(e, LibraryError::NotAllowed);
}

#[test]
fn stderr_1712_is_timeout() {
    let e = error_from_stderr("execution error: Timed out. (-1712)", "AB");
    assert_eq!(e, LibraryError::Timeout);
}

#[test]
fn stderr_1728_is_a_missing_playlist() {
    let e = error_from_stderr("execution error: Can't get playlist. (-1728)", "AB");
    assert_eq!(e, LibraryError::PlaylistMissing("AB".to_string()));
}

#[test]
fn stderr_not_running() {
    let e = error_from_stderr("PONTICELLO_NOT_RUNNING", "AB");
    assert_eq!(e, LibraryError::NotRunning);
}

#[test]
fn other_stderr_is_failed() {
    let e = error_from_stderr("boom", "AB");
    assert_eq!(e, LibraryError::Failed("boom".to_string()));
}
