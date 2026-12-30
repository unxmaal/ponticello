use ponticello_bridge::library::LibraryError;
use ponticello_bridge::photobook::{Item, PhotoBook, PhotosApp, RawAlbum};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tempfile::TempDir;

const SOI: [u8; 2] = [0xff, 0xd8];
const EOI: [u8; 2] = [0xff, 0xd9];

// Arguments of osascript: -l JavaScript - COMMAND ...
const EXPORTS: &str = r#"printf picture > "$6/IMG 1.jpeg""#;

fn program(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    let script = format!("#!/bin/sh\nDIR='{}'\n{body}\n", dir.display());
    fs::write(&path, script).expect("script");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("mode");
    path
}

fn sips(width: u32, height: u32) -> String {
    format!(
        r#"if [ "$1" = -g ]; then
  printf '%s\n  pixelWidth: {width}\n  pixelHeight: {height}\n' "$5"
  exit 0
fi
printf '%s\n' "$@" > "$DIR/converted"
out=; before=
for a in "$@"; do
  [ "$before" = --out ] && out=$a
  case $a in *.jpeg) [ -f "$a" ] || exit 1 ;; esac
  before=$a
done
cp "$DIR/made.jpg" "$out""#
    )
}

fn stand_ins(script: &str, sips_body: &str) -> (TempDir, PhotosApp) {
    let dir = tempfile::tempdir().expect("temp dir");
    let photos = PhotosApp {
        osascript: program(dir.path(), "osascript", script),
        sips: program(dir.path(), "sips", sips_body),
        open: program(dir.path(), "open", r#"printf '%s\n' "$@" >> "$DIR/opened""#),
        timeout: Duration::from_secs(20),
    };
    fs::write(dir.path().join("made.jpg"), jpeg(&[])).expect("fixture");
    fs::create_dir(dir.path().join("folder")).expect("folder");
    (dir, photos)
}

fn prints(json: &str) -> (TempDir, PhotosApp) {
    stand_ins(&format!("printf '%s\\n' '{json}'"), &sips(10, 10))
}

fn read(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).expect("file")
}

fn listed(folder: &Path) -> Vec<PathBuf> {
    fs::read_dir(folder)
        .expect("folder")
        .map(|entry| entry.expect("entry").path())
        .collect()
}

fn segment(marker: u8, body: &[u8]) -> Vec<u8> {
    let length = u16::try_from(body.len() + 2).expect("short");
    let mut bytes = vec![0xff, marker];
    bytes.extend(length.to_be_bytes());
    bytes.extend(body);
    bytes
}

// A scan with a stuffed FF and a restart marker in its data.
fn scan() -> Vec<u8> {
    let mut bytes = segment(0xda, &[1, 1, 0, 0, 63, 0]);
    bytes.extend([0x12, 0xff, 0x00, 0x34, 0xff, 0xd0, 0x56]);
    bytes
}

fn jpeg(headers: &[Vec<u8>]) -> Vec<u8> {
    let mut bytes = SOI.to_vec();
    bytes.extend(headers.concat());
    bytes.extend(segment(0xdb, &[0; 65]));
    bytes.extend(scan());
    bytes.extend(EOI);
    bytes
}

// IFD0 with the orientation and a pointer to a GPS part.
fn exif(orientation: u16, little: bool) -> Vec<u8> {
    let two = |n: u16| {
        if little {
            n.to_le_bytes()
        } else {
            n.to_be_bytes()
        }
    };
    let four = |n: u32| {
        if little {
            n.to_le_bytes()
        } else {
            n.to_be_bytes()
        }
    };
    let mut bytes = b"Exif\0\0".to_vec();
    bytes.extend(if little { b"II" } else { b"MM" });
    bytes.extend(two(42));
    bytes.extend(four(8));
    bytes.extend(two(2));
    bytes.extend(two(0x0112));
    bytes.extend(two(3));
    bytes.extend(four(1));
    bytes.extend(two(orientation));
    bytes.extend(two(0));
    bytes.extend(two(0x8825));
    bytes.extend(two(4));
    bytes.extend(four(1));
    bytes.extend(four(38));
    bytes.extend(four(0));
    bytes.extend(b"GPS 52.5200 13.4050");
    segment(0xe1, &bytes)
}

fn export(photos: &PhotosApp, dir: &TempDir) -> Result<PathBuf, LibraryError> {
    photos.export("ITEM", &dir.path().join("folder"))
}

fn converted(made: &[u8]) -> (TempDir, Result<PathBuf, LibraryError>) {
    let (dir, photos) = stand_ins(EXPORTS, &sips(10, 10));
    fs::write(dir.path().join("made.jpg"), made).expect("fixture");
    let result = export(&photos, &dir);
    (dir, result)
}

fn refused(made: &[u8]) {
    let (dir, result) = converted(made);
    assert!(matches!(result, Err(LibraryError::Failed(_))), "{result:?}");
    assert_eq!(listed(&dir.path().join("folder")), Vec::<PathBuf>::new());
}

#[test]
fn albums_are_read() {
    let (_dir, photos) = prints(r#"[["A1/L0/040","Y2",52],["B2/L0/040","Ärzte",0]]"#);
    assert_eq!(
        photos.albums(),
        Ok(vec![
            ("A1/L0/040".to_string(), "Y2".to_string()),
            ("B2/L0/040".to_string(), "Ärzte".to_string()),
        ])
    );
}

const ALBUM: &str = r#"{"id":"A1","name":"Y2","items":{"id":["P1","P2"],"filename":["IMG_1.JPG","two.png"],"taken":[1213450212,-5],"width":[4000,678],"height":[3000,276],"size":[1234567,89]}}"#;

#[test]
fn an_album_is_read() {
    let (_dir, photos) = prints(ALBUM);
    let item = |id: &str, filename: &str, taken, width, height, size| Item {
        id: id.to_string(),
        filename: filename.to_string(),
        taken,
        width,
        height,
        size,
    };
    assert_eq!(
        photos.album("A1"),
        Ok(RawAlbum {
            id: "A1".to_string(),
            name: "Y2".to_string(),
            items: vec![
                item("P1", "IMG_1.JPG", 1_213_450_212, 4000, 3000, 1_234_567),
                item("P2", "two.png", -5, 678, 276, 89),
            ],
        })
    );
}

#[test]
fn columns_of_two_lengths_are_an_error() {
    let columns = [
        r#""id":["P1","P2"]"#,
        r#""filename":["IMG_1.JPG","two.png"]"#,
        r#""taken":[1213450212,-5]"#,
        r#""width":[4000,678]"#,
        r#""height":[3000,276]"#,
        r#""size":[1234567,89]"#,
    ];
    for column in columns {
        let (start, _) = column.rsplit_once(',').expect("two values");
        let short = ALBUM.replace(column, &format!("{start}]"));
        assert_ne!(short, ALBUM);
        let (_dir, photos) = prints(&short);
        let result = photos.album("A1");
        assert!(
            matches!(result, Err(LibraryError::Failed(_))),
            "{column}: {result:?}"
        );
    }
}

#[test]
fn a_missing_album_is_named() {
    let (_dir, photos) = stand_ins(
        "echo 'execution error: Error: Error: PONTICELLO_ALBUM_MISSING (-2700)' >&2\nexit 1",
        &sips(10, 10),
    );
    assert_eq!(
        photos.album("A1/L0/040"),
        Err(LibraryError::PlaylistMissing("A1/L0/040".to_string()))
    );
}

#[test]
fn one_picture_comes_out() {
    let (dir, photos) = stand_ins(EXPORTS, &sips(10, 10));
    let folder = dir.path().join("folder");
    let made = jpeg(&[segment(0xe0, b"JFIF\0 as sips wrote it")]);
    fs::write(dir.path().join("made.jpg"), &made).expect("fixture");
    let result = export(&photos, &dir).expect("export");
    assert_eq!(fs::read(&result).expect("result"), made);
    assert_eq!(result.parent(), Some(folder.as_path()));
    assert_eq!(listed(&folder), vec![result.clone()]);
    let args = read(dir.path(), "converted");
    let args: Vec<&str> = args.lines().collect();
    assert_eq!(
        args[..6],
        ["-s", "format", "jpeg", "-s", "formatOptions", "85"]
    );
    let given = Path::new(args[args.len() - 3]);
    assert_eq!(
        given.file_name().and_then(|n| n.to_str()),
        Some("IMG 1.jpeg")
    );
    // a new folder inside the one given
    assert_eq!(
        given.parent().and_then(Path::parent),
        Some(folder.as_path())
    );
    assert_eq!(
        args[args.len() - 2..],
        ["--out", result.to_str().expect("utf-8")]
    );
}

fn sips_arguments(width: u32, height: u32) -> Vec<String> {
    let (dir, photos) = stand_ins(EXPORTS, &sips(width, height));
    export(&photos, &dir).expect("export");
    read(dir.path(), "converted")
        .lines()
        .map(String::from)
        .collect()
}

#[test]
fn a_small_picture_is_not_enlarged() {
    for (width, height) in [(678, 276), (1440, 1440)] {
        let args = sips_arguments(width, height);
        assert!(!args.contains(&"-Z".to_string()), "{args:?}");
    }
}

#[test]
fn a_large_one_is_made_smaller() {
    for (width, height) in [(4000, 3000), (1080, 1920), (1441, 10)] {
        let args = sips_arguments(width, height);
        let at = args.iter().position(|a| a == "-Z").expect("-Z");
        assert_eq!(args[at + 1], "1440");
    }
}

#[test]
fn no_file_is_a_failure() {
    let (dir, photos) = stand_ins("echo '{}'", &sips(10, 10));
    let result = export(&photos, &dir);
    assert!(matches!(result, Err(LibraryError::Failed(_))), "{result:?}");
    assert_eq!(listed(&dir.path().join("folder")), Vec::<PathBuf>::new());
    assert!(!dir.path().join("converted").exists());
}

#[test]
fn photos_is_opened_once() {
    let script = r#"echo run >> "$DIR/runs"
if [ ! -e "$DIR/opened" ]; then echo PONTICELLO_NOT_RUNNING >&2; exit 1; fi
printf '%s' '[["A1","Y2",1]]'"#;
    let (dir, photos) = stand_ins(script, &sips(10, 10));
    assert_eq!(
        photos.albums(),
        Ok(vec![("A1".to_string(), "Y2".to_string())])
    );
    assert_eq!(read(dir.path(), "opened"), "-gja\nPhotos\n");
    assert_eq!(read(dir.path(), "runs"), "run\nrun\n");

    // One that never comes up is not opened again, and the wait ends with the caller's limit.
    let (dir, mut photos) = stand_ins("echo PONTICELLO_NOT_RUNNING >&2\nexit 1", &sips(10, 10));
    photos.timeout = Duration::from_millis(1500);
    let start = Instant::now();
    assert_eq!(photos.albums(), Err(LibraryError::NotRunning));
    assert!(start.elapsed() < Duration::from_secs(10));
    assert_eq!(read(dir.path(), "opened"), "-gja\nPhotos\n");
}

#[test]
fn a_hanging_script_ends() {
    let (_dir, mut photos) = stand_ins("exec sleep 30", &sips(10, 10));
    photos.timeout = Duration::from_millis(200);
    let start = Instant::now();
    assert_eq!(photos.albums(), Err(LibraryError::Timeout));
    assert!(start.elapsed() < Duration::from_secs(5));

    let (dir, mut photos) = stand_ins(EXPORTS, "exec sleep 30");
    photos.timeout = Duration::from_secs(2);
    let start = Instant::now();
    assert_eq!(export(&photos, &dir), Err(LibraryError::Timeout));
    assert!(start.elapsed() < Duration::from_secs(10));
}

#[test]
fn an_id_is_passed_whole() {
    let script = r#"for a in "$@"; do printf '[%s]\n' "$a"; done > "$DIR/args"
exit 1"#;
    let (dir, photos) = stand_ins(script, &sips(10, 10));
    let id = "9F1 x/L0/001 $(y)";
    let _ = photos.album(id);
    assert_eq!(
        read(dir.path(), "args"),
        format!("[-l]\n[JavaScript]\n[-]\n[album]\n[{id}]\n")
    );
    let _ = photos.export(id, &dir.path().join("folder"));
    let args = read(dir.path(), "args");
    assert!(
        args.starts_with(&format!("[-l]\n[JavaScript]\n[-]\n[export]\n[{id}]\n[")),
        "{args}"
    );
}

#[test]
fn private_parts_are_cut_out() {
    let app0 = segment(0xe0, b"JFIF\0\x01\x01");
    let icc = segment(0xe2, b"ICC_PROFILE\0\x01\x01colours");
    let adobe = segment(0xee, b"Adobe\0d\0\0\0\0\x01");
    let made = jpeg(&[
        app0.clone(),
        exif(1, false),
        icc.clone(),
        segment(0xed, b"Photoshop 3.0\0 a name"),
        adobe.clone(),
        segment(0xfe, b"a comment"),
    ]);
    let wanted = jpeg(&[app0.clone(), icc.clone(), adobe.clone()]);
    let (_dir, result) = converted(&made);
    let out = fs::read(result.expect("export")).expect("result");
    assert_eq!(out, wanted);

    // Every other private kind, a second picture named by APP2, parts between two scans,
    // and what follows the end of the picture.
    let mut made = SOI.to_vec();
    made.extend(app0.clone());
    for marker in [0xe1, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9] {
        made.extend(segment(marker, b"secret"));
    }
    for marker in [0xea, 0xeb, 0xec, 0xed, 0xef, 0xfe] {
        made.extend(segment(marker, b"secret"));
    }
    made.extend(segment(0xe2, b"MPF\0secret"));
    made.extend(scan());
    made.extend(segment(0xfe, b"secret"));
    made.extend(scan());
    made.extend(EOI);
    made.extend(jpeg(&[segment(0xe1, b"secret")]));
    let mut wanted = SOI.to_vec();
    wanted.extend(app0);
    wanted.extend(scan());
    wanted.extend(scan());
    wanted.extend(EOI);
    let (_dir, result) = converted(&made);
    let out = fs::read(result.expect("export")).expect("result");
    assert_eq!(out, wanted);
}

#[test]
fn a_file_that_is_no_jpeg_is_a_failure() {
    refused(b"\x89PNG\r\n\x1a\nnot a jpeg");
    refused(b"");
}

#[test]
fn a_torn_jpeg_is_a_failure() {
    let mut long = SOI.to_vec();
    long.extend([0xff, 0xe1, 0x01, 0xf4]);
    long.extend(b"Exif\0\0 and no more");
    refused(&long);
    // cut in the picture data
    let whole = jpeg(&[]);
    refused(&whole[..whole.len() - 4]);
}

#[test]
fn a_rotation_left_in_is_a_failure() {
    refused(&jpeg(&[exif(6, false)]));
    refused(&jpeg(&[exif(6, true)]));
}
