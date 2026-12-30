use ponticello_bridge::gallery::Gallery;
use ponticello_bridge::library::LibraryError;
use ponticello_bridge::photobook::{Item, PhotoBook, RawAlbum};
use ponticello_proto::photos::{photo_id, Photos};
use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

const INSTANCE: &str = "0a1b2c3d";

#[derive(Default)]
struct World {
    albums: Mutex<Vec<RawAlbum>>,
    log: Mutex<Vec<String>>,
    failing: Mutex<BTreeSet<String>>,
    now: AtomicI64,
    seconds_each: AtomicI64,
    seconds_an_album: AtomicI64,
}

impl World {
    fn exports(&self) -> Vec<String> {
        let log = self.log.lock().unwrap();
        log.iter()
            .filter_map(|call| call.strip_prefix("export ").map(str::to_string))
            .collect()
    }
}

struct Book(Arc<World>);

impl PhotoBook for Book {
    fn albums(&self) -> Result<Vec<(String, String)>, LibraryError> {
        self.0.log.lock().unwrap().push("albums".to_string());
        let albums = self.0.albums.lock().unwrap();
        Ok(albums
            .iter()
            .map(|a| (a.id.clone(), a.name.clone()))
            .collect())
    }

    fn album(&self, id: &str) -> Result<RawAlbum, LibraryError> {
        self.0.log.lock().unwrap().push(format!("album {id}"));
        let slow = self.0.seconds_an_album.load(Ordering::SeqCst);
        self.0.now.fetch_add(slow, Ordering::SeqCst);
        let albums = self.0.albums.lock().unwrap();
        albums
            .iter()
            .find(|a| a.id == id)
            .cloned()
            .ok_or_else(|| LibraryError::PlaylistMissing(id.to_string()))
    }

    fn export(&self, item: &str, folder: &Path) -> Result<PathBuf, LibraryError> {
        let mut log = self.0.log.lock().unwrap();
        log.push(format!("export {item}"));
        self.0
            .now
            .fetch_add(self.0.seconds_each.load(Ordering::SeqCst), Ordering::SeqCst);
        if self.0.failing.lock().unwrap().contains(item) {
            return Err(LibraryError::Failed("no file".to_string()));
        }
        let made = folder.join(format!("export-7-{}.jpg", log.len()));
        fs::write(&made, format!("jpeg of {item}"))
            .map_err(|e| LibraryError::Failed(e.to_string()))?;
        Ok(made)
    }
}

fn item(id: &str) -> Item {
    Item {
        id: id.to_string(),
        filename: format!("{id}.HEIC"),
        taken: 1_213_444_800,
        width: 4000,
        height: 3000,
        size: 1_000_000,
    }
}

fn id_of(item: &Item) -> String {
    photo_id(
        INSTANCE,
        &item.id,
        &item.filename,
        item.taken,
        item.width,
        item.height,
        item.size,
    )
}

fn file_of(folder: &Path, item: &Item) -> PathBuf {
    let id = id_of(item);
    folder.join(format!("{}.jpg", id.rsplit('-').next().unwrap()))
}

fn album(id: &str, items: &[Item]) -> RawAlbum {
    RawAlbum {
        id: id.to_string(),
        name: format!("name of {id}"),
        items: items.to_vec(),
    }
}

fn world(albums: Vec<RawAlbum>) -> Arc<World> {
    let world = World::default();
    *world.albums.lock().unwrap() = albums;
    world.now.store(1_000_000, Ordering::SeqCst);
    Arc::new(world)
}

fn gallery(world: &Arc<World>, albums: &[&str], folder: &Path) -> Gallery {
    let clock = world.clone();
    Gallery::new(
        Box::new(Book(world.clone())),
        albums.iter().map(|a| a.to_string()).collect(),
        INSTANCE,
        folder.to_path_buf(),
        Box::new(move || clock.now.load(Ordering::SeqCst)),
    )
}

fn ids(reply: &Photos) -> Vec<Vec<String>> {
    reply
        .albums
        .iter()
        .map(|a| a.photos.iter().map(|p| p.id.clone()).collect())
        .collect()
}

fn listing(folder: &Path) -> BTreeSet<String> {
    fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect()
}

fn local(seconds: i64) -> String {
    let output = Command::new("/bin/date")
        .args(["-r", &seconds.to_string(), "+%Y-%m-%d %H%M%S"])
        .output()
        .unwrap();
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

#[test]
fn a_picture_is_made_once() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("photos");
    let mut undated = item("B");
    undated.taken = 0;
    let items = [item("A"), undated];
    let world = world(vec![album("one", &items)]);
    let gallery = gallery(&world, &["one"], &folder);

    let first = gallery.photos().unwrap();
    let second = gallery.photos().unwrap();

    assert_eq!(world.exports(), ["A", "B"]);
    assert_eq!(first, second);
    assert_eq!(first.albums[0].id, "one");
    assert_eq!(first.albums[0].name, "name of one");
    let photo = &first.albums[0].photos[0];
    assert_eq!(photo.id, id_of(&items[0]));
    assert_eq!(photo.name, "A.HEIC");
    assert_eq!(photo.taken, local(1_213_444_800));
    assert_eq!(first.albums[0].photos[1].taken, "");
    assert_eq!(photo.size, "jpeg of A".len() as u64);
    assert_eq!(photo.rev, gallery.open(&photo.id).unwrap().rev());
    let mode = fs::metadata(&folder).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
}

#[test]
fn time_runs_out() {
    let dir = tempfile::tempdir().unwrap();
    let items: Vec<Item> = ["A", "B", "C", "D", "E"].map(item).to_vec();
    let world = world(vec![album("one", &items)]);
    world.seconds_each.store(12, Ordering::SeqCst);
    let gallery = gallery(&world, &["one"], dir.path());

    let first = gallery.photos().unwrap();
    assert_eq!(first.albums[0].photos.len(), 3);
    assert_eq!(first.pending, 2);

    let second = gallery.photos().unwrap();
    assert_eq!(second.albums[0].photos.len(), 5);
    assert_eq!(second.pending, 0);
}

#[test]
fn a_slow_album_leaves_less_time() {
    let dir = tempfile::tempdir().unwrap();
    let items: Vec<Item> = ["A", "B", "C", "D", "E"].map(item).to_vec();
    let world = world(vec![album("one", &items)]);
    world.seconds_an_album.store(18, Ordering::SeqCst);
    world.seconds_each.store(12, Ordering::SeqCst);
    let first = gallery(&world, &["one"], dir.path()).photos().unwrap();
    assert_eq!(first.albums[0].photos.len(), 1);
    assert_eq!(first.pending, 4);
}

#[test]
fn a_failure_is_named_and_rests() {
    let dir = tempfile::tempdir().unwrap();
    let items = [item("A"), item("B")];
    let world = world(vec![album("one", &items)]);
    world.failing.lock().unwrap().insert("A".to_string());
    let gallery = gallery(&world, &["one"], dir.path());

    let first = gallery.photos().unwrap();
    assert_eq!(first.failed, [id_of(&items[0])]);
    assert_eq!(first.pending, 0);
    assert_eq!(ids(&first), [vec![id_of(&items[1])]]);

    world.now.fetch_add(3599, Ordering::SeqCst);
    let resting = gallery.photos().unwrap();
    assert_eq!(resting.failed, [id_of(&items[0])]);
    assert_eq!(world.exports(), ["A", "B"]);

    world.now.fetch_add(1, Ordering::SeqCst);
    world.failing.lock().unwrap().clear();
    let after = gallery.photos().unwrap();
    assert_eq!(world.exports(), ["A", "B", "A"]);
    assert_eq!(after.failed, Vec::<String>::new());
    assert_eq!(after.albums[0].photos.len(), 2);
}

#[test]
fn a_video_is_left_out() {
    let dir = tempfile::tempdir().unwrap();
    let mut video = item("a");
    video.filename = "a.MOV".to_string();
    let world = world(vec![album("one", &[video, item("B")])]);
    let gallery = gallery(&world, &["one"], dir.path());

    let reply = gallery.photos().unwrap();

    assert_eq!(world.exports(), ["B"]);
    assert_eq!(ids(&reply), [vec![id_of(&item("B"))]]);
    assert_eq!(reply.pending, 0);
    assert_eq!(reply.failed, Vec::<String>::new());
}

#[test]
fn a_picture_in_two_albums_is_made_once() {
    let dir = tempfile::tempdir().unwrap();
    let both = [item("A"), item("B")];
    let world = world(vec![album("one", &both), album("two", &both)]);
    world.failing.lock().unwrap().insert("B".to_string());
    let gallery = gallery(&world, &["one", "two"], dir.path());

    let reply = gallery.photos().unwrap();

    assert_eq!(world.exports(), ["A", "B"]);
    let id = id_of(&item("A"));
    assert_eq!(ids(&reply), [vec![id.clone()], vec![id]]);
    assert_eq!(reply.failed, [id_of(&item("B"))]);
    assert_eq!(reply.pending, 0);
}

#[test]
fn what_left_the_album_is_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let world = world(vec![album("one", &[item("A"), item("B")])]);
    let gallery = gallery(&world, &["one"], dir.path());
    gallery.photos().unwrap();
    assert!(file_of(dir.path(), &item("A")).exists());

    *world.albums.lock().unwrap() = vec![album("one", &[item("B")])];
    let reply = gallery.photos().unwrap();

    assert_eq!(ids(&reply), [vec![id_of(&item("B"))]]);
    assert!(!file_of(dir.path(), &item("A")).exists());
    assert!(file_of(dir.path(), &item("B")).exists());
    assert!(gallery.open(&id_of(&item("A"))).is_none());
}

#[test]
fn an_album_that_fails_deletes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let world = world(vec![album("one", &[item("A")]), album("two", &[item("B")])]);
    let gallery = gallery(&world, &["one", "two"], dir.path());
    gallery.photos().unwrap();
    fs::write(dir.path().join("export-1-0.jpg"), "half").unwrap();
    let before = listing(dir.path());

    *world.albums.lock().unwrap() = vec![album("one", &[])];

    assert!(gallery.photos().is_err());
    assert_eq!(listing(dir.path()), before);
    assert_eq!(before.len(), 3);
}

#[test]
fn no_albums_ask_nobody() {
    let dir = tempfile::tempdir().unwrap();
    let world = world(vec![album("one", &[item("A")])]);
    let gallery = gallery(&world, &[], dir.path());

    let reply = gallery.photos().unwrap();

    assert_eq!(reply.albums, []);
    assert_eq!(reply.pending, 0);
    assert_eq!(reply.failed, Vec::<String>::new());
    assert_eq!(*world.log.lock().unwrap(), Vec::<String>::new());
}

#[test]
fn only_ids_of_ours_open() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("photos");
    let world = world(vec![album("one", &[item("A")])]);
    let gallery = gallery(&world, &["one"], &folder);
    gallery.photos().unwrap();
    let right = id_of(&item("A"));
    let hex = right.rsplit('-').next().unwrap();
    let unnamed = item("Z");
    fs::write(file_of(&folder, &unnamed), "not named").unwrap();
    fs::write(dir.path().join("x.jpg"), "outside").unwrap();

    assert!(gallery.open(&format!("ph-ffffffff-{hex}")).is_none());
    assert!(gallery.open("ph-../../x").is_none());
    assert!(gallery.open(&format!("ph-{INSTANCE}-../../x")).is_none());
    assert!(gallery.open(&id_of(&unnamed)).is_none());
    let mut text = String::new();
    let mut opened = gallery.open(&right).unwrap();
    opened.file.read_to_string(&mut text).unwrap();
    assert_eq!(text, "jpeg of A");
    assert_eq!(opened.size, 9);
}

#[test]
fn strange_files_stay() {
    let dir = tempfile::tempdir().unwrap();
    let strange = [
        "notes.txt",
        "0123456789abcde.jpg",
        "0123456789ABCDEF.jpg",
        "0123456789abcdeg.jpg",
        "0123456789abcdef.png",
        "my-export-1.jpg",
    ];
    for name in strange {
        fs::write(dir.path().join(name), "mine").unwrap();
    }
    fs::create_dir(dir.path().join("fedcba9876543210.jpg")).unwrap();
    let world = world(vec![album("one", &[])]);
    let gallery = gallery(&world, &["one"], dir.path());

    gallery.photos().unwrap();

    let left = listing(dir.path());
    for name in strange {
        assert!(left.contains(name), "{name} is gone");
    }
    assert!(left.contains("fedcba9876543210.jpg"));
}

#[test]
fn a_half_made_file_is_not_served() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("photos");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("export-1-0.jpg"), "half").unwrap();
    fs::create_dir(folder.join("export-1-1")).unwrap();
    fs::write(folder.join("export-1-1/IMG.jpeg"), "given").unwrap();
    let outside = dir.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("keep"), "keep").unwrap();
    std::os::unix::fs::symlink(&outside, folder.join("export-1-2")).unwrap();
    let world = world(vec![album("one", &[item("A")])]);
    world.failing.lock().unwrap().insert("A".to_string());
    let gallery = gallery(&world, &["one"], &folder);

    let reply = gallery.photos().unwrap();

    assert_eq!(ids(&reply), [Vec::<String>::new()]);
    assert!(gallery.open(&id_of(&item("A"))).is_none());
    assert_eq!(listing(&folder), BTreeSet::new());
    assert!(outside.join("keep").exists());
}

#[test]
fn after_a_restart_nothing_is_made_again() {
    let dir = tempfile::tempdir().unwrap();
    let world = world(vec![album("one", &[item("A"), item("B")])]);
    let first = gallery(&world, &["one"], dir.path()).photos().unwrap();

    let second = gallery(&world, &["one"], dir.path()).photos().unwrap();

    assert_eq!(world.exports(), ["A", "B"]);
    assert_eq!(first, second);
}
