use ponticello_sync::m3u::{render, Line};

fn line(seconds: u32, artist: &str, title: &str, rel_path: &str) -> Line {
    Line {
        seconds,
        artist: artist.to_string(),
        title: title.to_string(),
        rel_path: rel_path.to_string(),
    }
}

#[test]
fn one_line() {
    let text = render(&[line(121, "Blur", "Song 2", "Music/Blur/x.mp3")]);
    assert_eq!(
        text,
        "#EXTM3U\n#EXTINF:121,Blur - Song 2\n../Music/Blur/x.mp3\n"
    );
}

#[test]
fn empty_is_only_the_header() {
    assert_eq!(render(&[]), "#EXTM3U\n");
}

#[test]
fn order_and_repeats_stay() {
    let text = render(&[
        line(10, "A", "One", "Music/a.mp3"),
        line(10, "B", "Two", "Music/b.mp3"),
        line(10, "A", "One", "Music/a.mp3"),
        line(10, "C", "Three", "Music/c.mp3"),
    ]);
    let paths: Vec<&str> = text.lines().filter(|l| !l.starts_with('#')).collect();
    assert_eq!(
        paths,
        vec![
            "../Music/a.mp3",
            "../Music/b.mp3",
            "../Music/a.mp3",
            "../Music/c.mp3"
        ]
    );
}

#[test]
fn a_line_break_in_a_title_cannot_add_a_line() {
    let text = render(&[line(121, "Blur", "x\n../../evil", "Music/Blur/x.mp3")]);
    assert_eq!(text.lines().filter(|l| !l.starts_with('#')).count(), 1);
}

#[test]
fn no_artist_no_dash() {
    let text = render(&[line(121, "", "Song 2", "Music/Blur/x.mp3")]);
    assert_eq!(text, "#EXTM3U\n#EXTINF:121,Song 2\n../Music/Blur/x.mp3\n");
}

#[test]
fn a_path_starting_with_a_hash_is_not_a_comment() {
    let text = render(&[line(121, "Blur", "Song 2", "#odd.mp3")]);
    let paths: Vec<&str> = text.lines().filter(|l| !l.starts_with("#EXT")).collect();
    assert_eq!(paths.len(), 1);
    assert!(paths.iter().all(|l| l.starts_with("../")));
}
