use ponticello_bridge::library::{Library, LibraryError, RawPlaylist};
use ponticello_testkit::fake_library::FakeLibrary;
use ponticello_testkit::mp3;

fn playlist(pid: &str) -> RawPlaylist {
    RawPlaylist {
        pid: pid.to_string(),
        name: "Y2 Sync".to_string(),
        tracks: vec![],
    }
}

#[test]
fn an_mp3_starts_with_a_frame() {
    let bytes = mp3::silent(10, 1);
    assert_eq!(&bytes[..4], &[0xFF, 0xFB, 0x90, 0x64]);
    assert_eq!(bytes.len(), 4170);
}

#[test]
fn two_seeds_differ() {
    let a = mp3::silent(10, 1);
    let b = mp3::silent(10, 2);
    assert_eq!(a.len(), b.len());
    assert_ne!(a, b);
}

#[test]
fn the_fake_answers_and_counts() {
    let fake = FakeLibrary::new(vec![playlist("AAAAAAAAAAAAAAAA")]);
    let p = fake.playlist("AAAAAAAAAAAAAAAA").expect("returns it");
    assert_eq!(p.pid, "AAAAAAAAAAAAAAAA");
    assert_eq!(fake.calls(), 1);
}

#[test]
fn the_fake_can_fail() {
    let fake = FakeLibrary::new(vec![playlist("AAAAAAAAAAAAAAAA")]);
    fake.fail_with(LibraryError::Timeout);
    assert_eq!(fake.list(), Err(LibraryError::Timeout));
    assert!(matches!(
        fake.playlist("AAAAAAAAAAAAAAAA"),
        Err(LibraryError::Timeout)
    ));
    fake.heal();
    assert!(fake.list().is_ok());
    assert!(fake.playlist("AAAAAAAAAAAAAAAA").is_ok());
}
