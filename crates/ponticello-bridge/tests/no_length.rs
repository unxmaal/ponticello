use ponticello_bridge::library::LibraryError;
use ponticello_bridge::music::parse_playlist;

fn playlist(seconds: &str, size: &str) -> String {
    format!(
        r#"{{"pid":"AAAAAAAAAAAAAAAA","name":"Y2 Sync","tracks":{{"pid":["1111111111111111","2222222222222222"],"name":["One","Two"],"artist":["A","B"],"album":["X","Y"],"albumArtist":["","B"],"track":[1,2],"disc":[1,1],"seconds":{seconds},"size":{size},"kind":["MPEG audio file","MPEG audio file"],"class":["fileTrack","fileTrack"]}},"files":{{"1111111111111111":"/m/one.mp3","2222222222222222":"/m/two.mp3"}}}}"#
    )
}

#[test]
fn a_null_length_is_zero() {
    let json = playlist("[1.5,null]", "[10,20]");
    let result = parse_playlist(&json);
    assert!(result.is_ok());
    let p = result.unwrap();
    assert_eq!(p.tracks.len(), 2);
    assert_eq!(p.tracks[0].seconds, 1.5);
    assert_eq!(p.tracks[1].seconds, 0.0);
}

#[test]
fn a_null_size_is_zero() {
    let json = playlist("[1.5,2.5]", "[10,null]");
    let result = parse_playlist(&json);
    assert!(result.is_ok());
    let p = result.unwrap();
    assert_eq!(p.tracks.len(), 2);
    assert_eq!(p.tracks[0].size, 10);
    assert_eq!(p.tracks[1].size, 0);
}

#[test]
fn a_missing_column_is_still_refused() {
    let json = r#"{"pid":"AAAAAAAAAAAAAAAA","name":"Y2 Sync","tracks":{"pid":["1111111111111111"],"name":["One"],"artist":["A"],"album":["X"],"albumArtist":[""],"track":[1],"disc":[1],"size":[10],"kind":["MPEG audio file"],"class":["fileTrack"]},"files":{}}"#;
    assert!(matches!(parse_playlist(json), Err(LibraryError::Failed(_))));
}
