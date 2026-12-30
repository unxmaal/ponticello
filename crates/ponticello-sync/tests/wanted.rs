use std::collections::BTreeMap;

use ponticello_proto::wire::{Absent, Playlist, PlaylistInfo, SnapshotInfo, Song};
use ponticello_sync::model::{Entry, SyncError, TrackInfo, Wanted};
use ponticello_sync::wanted::fetch;
use ponticello_testkit::fake_provider::FakeProvider;

fn song(name: &str) -> Song {
    Song {
        id: format!("tr-{name}"),
        is_dir: false,
        title: format!("Title {name}"),
        artist: "Artist".to_owned(),
        album: "Album".to_owned(),
        display_album_artist: "Band".to_owned(),
        track: 2,
        disc_number: 3,
        duration: 61,
        size: 1234,
        suffix: "mp3".to_owned(),
        content_type: "audio/mpeg".to_owned(),
        ponticello_rev: Some("1234-7".to_owned()),
    }
}

fn info(name: &str) -> TrackInfo {
    TrackInfo {
        id: format!("tr-{name}"),
        rev: "1234-7".to_owned(),
        title: format!("Title {name}"),
        artist: "Artist".to_owned(),
        album: "Album".to_owned(),
        album_artist: "Band".to_owned(),
        track: 2,
        disc: 3,
        seconds: 61,
        size: 1234,
        suffix: "mp3".to_owned(),
    }
}

fn track(name: &str) -> Entry {
    Entry::Track(info(name))
}

fn held(name: &str) -> Entry {
    Entry::Held(format!("tr-{name}"))
}

fn absent(name: &str, position: u32) -> Absent {
    Absent {
        id: format!("tr-{name}"),
        title: format!("Title {name}"),
        reason: "why".to_owned(),
        position,
    }
}

fn playlist(id: &str, entry: Vec<Song>) -> Playlist {
    Playlist {
        info: PlaylistInfo {
            id: id.to_owned(),
            name: format!("Name {id}"),
            song_count: entry.len() as u32,
            duration: 0,
            created: "2026-12-26T21:05:56Z".to_owned(),
            changed: "2026-12-26T21:05:56Z".to_owned(),
        },
        entry,
        ponticello: Some(SnapshotInfo {
            generation: "g1".to_owned(),
            as_of: 1,
            stale: false,
            held: Vec::new(),
            skipped: Vec::new(),
            unapplied: 0,
        }),
    }
}

fn snapshot(playlist: &mut Playlist) -> &mut SnapshotInfo {
    playlist.ponticello.as_mut().unwrap()
}

fn provider(content: Vec<Playlist>) -> FakeProvider {
    FakeProvider::new(content, BTreeMap::new())
}

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|id| id.to_string()).collect()
}

fn fetch_from(content: Vec<Playlist>, list: &[&str]) -> Result<Wanted, SyncError> {
    fetch(&provider(content), &ids(list))
}

fn two(first: &str, second: &str) -> Vec<Playlist> {
    let mut a = playlist("pl-a", vec![song("A")]);
    let mut b = playlist("pl-b", vec![song("B")]);
    snapshot(&mut a).generation = first.to_owned();
    snapshot(&mut b).generation = second.to_owned();
    vec![a, b]
}

fn listed(provider: &FakeProvider) -> usize {
    provider.log().iter().filter(|l| *l == "playlists").count()
}

#[test]
fn entries_and_held_are_in_place() {
    let mut list = playlist("pl-a", vec![song("A"), song("C")]);
    snapshot(&mut list).held = vec![absent("B", 1)];
    let wanted = fetch_from(vec![list], &["pl-a"]).unwrap();
    assert_eq!(wanted.generation, "g1");
    assert_eq!(wanted.playlists.len(), 1);
    assert_eq!(wanted.playlists[0].id, "pl-a");
    assert_eq!(wanted.playlists[0].name, "Name pl-a");
    let entries = vec![track("A"), held("B"), track("C")];
    assert_eq!(wanted.playlists[0].entries, entries);
}

#[test]
fn skipped_ones_leave_no_gap() {
    let mut list = playlist("pl-a", vec![song("A"), song("C")]);
    snapshot(&mut list).skipped = vec![absent("S", 1)];
    snapshot(&mut list).held = vec![absent("B", 2)];
    let wanted = fetch_from(vec![list], &["pl-a"]).unwrap();
    let entries = vec![track("A"), held("B"), track("C")];
    assert_eq!(wanted.playlists[0].entries, entries);
}

#[test]
fn stale_is_passed_on() {
    let mut content = two("g1", "g1");
    assert!(
        !fetch_from(content.clone(), &["pl-a", "pl-b"])
            .unwrap()
            .stale
    );
    snapshot(&mut content[1]).stale = true;
    assert!(fetch_from(content, &["pl-a", "pl-b"]).unwrap().stale);
}

#[test]
fn unapplied_is_passed_on() {
    let mut content = two("g1", "g1");
    snapshot(&mut content[1]).unapplied = 3;
    let wanted = fetch_from(content, &["pl-a", "pl-b"]).unwrap();
    assert_eq!(wanted.unapplied, 3);
}

#[test]
fn an_id_the_source_does_not_list_is_an_error() {
    let content = vec![playlist("pl-a", vec![song("A")])];
    match fetch_from(content, &["pl-a", "pl-gone"]) {
        Err(SyncError::Source(message)) => assert!(message.contains("pl-gone"), "{message}"),
        other => panic!("not a Source error: {other:?}"),
    }
}

#[test]
fn two_generations_try_once_more() {
    let provider = provider(two("g1", "g2"));
    provider.then(two("g3", "g3"));
    let wanted = fetch(&provider, &ids(&["pl-a", "pl-b"])).unwrap();
    assert_eq!(wanted.generation, "g3");
    assert_eq!(wanted.playlists.len(), 2);
    assert_eq!(listed(&provider), 2);
}

#[test]
fn two_generations_twice_is_an_error() {
    let provider = provider(two("g1", "g2"));
    let result = fetch(&provider, &ids(&["pl-a", "pl-b"]));
    assert_eq!(result, Err(SyncError::SourceMoved));
    assert_eq!(listed(&provider), 2);
}

#[test]
fn no_revision_uses_the_size() {
    let mut bare = song("A");
    bare.ponticello_rev = None;
    let wanted = fetch_from(vec![playlist("pl-a", vec![bare])], &["pl-a"]).unwrap();
    let expected = TrackInfo {
        rev: "size-1234".to_owned(),
        ..info("A")
    };
    assert_eq!(wanted.playlists[0].entries, vec![Entry::Track(expected)]);
}

#[test]
fn a_song_of_size_zero_is_an_error() {
    let mut empty = song("A");
    empty.size = 0;
    let result = fetch_from(vec![playlist("pl-a", vec![empty])], &["pl-a"]);
    assert!(matches!(result, Err(SyncError::Source(_))), "{result:?}");
}

#[test]
fn no_ids_is_an_error() {
    let provider = provider(vec![playlist("pl-a", vec![song("A")])]);
    let result = fetch(&provider, &[]);
    assert!(matches!(result, Err(SyncError::Source(_))), "{result:?}");
}
