use ponticello_proto::photos::{photo_id, photo_path, Album, Photo, Photos};

fn id(item: &str, filename: &str, taken: i64, width: u32, height: u32, size: u64) -> String {
    photo_id("5ca1ab1e", item, filename, taken, width, height, size)
}

fn photo(name: &str, taken: &str) -> Photo {
    Photo {
        id: "ph-5ca1ab1e-1a2b3c4d5e6f7a8b".to_string(),
        name: name.to_string(),
        taken: taken.to_string(),
        size: 3,
        rev: "3-1".to_string(),
    }
}

fn same(part: &str, _max_bytes: usize) -> String {
    part.to_string()
}

#[test]
fn the_id_has_its_form() {
    let made = id("item", "IMG_0412.HEIC", 1_213_450_212, 4000, 3000, 5);
    let hex = made.strip_prefix("ph-5ca1ab1e-").expect("prefix");
    assert_eq!(hex.len(), 16);
    assert!(hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
}

#[test]
fn each_part_changes_the_id() {
    let base = id("item", "a.jpg", 1, 2, 3, 4);
    let changed = [
        id("iteM", "a.jpg", 1, 2, 3, 4),
        id("item", "b.jpg", 1, 2, 3, 4),
        id("item", "a.jpg", 9, 2, 3, 4),
        id("item", "a.jpg", 1, 9, 3, 4),
        id("item", "a.jpg", 1, 2, 9, 4),
        id("item", "a.jpg", 1, 2, 3, 9),
    ];
    for (part, other) in changed.iter().enumerate() {
        assert_ne!(&base, other, "part {part}");
    }
}

#[test]
fn parts_do_not_run_together() {
    assert_ne!(id("a", "b1", 1, 2, 3, 4), id("ab", "1", 1, 2, 3, 4));
}

#[test]
fn the_path_is_as_agreed() {
    let photo = photo("IMG_0412.HEIC", "2008-06-14 153012");
    assert_eq!(
        photo_path("Y2", &photo, &same),
        "Y2/2008-06-14 153012 IMG_0412 ~1a2b3c4d.jpg"
    );
}

#[test]
fn no_date_goes_last() {
    let photo = photo("IMG_0412.HEIC", "");
    assert_eq!(
        photo_path("Y2", &photo, &same),
        "Y2/undated IMG_0412 ~1a2b3c4d.jpg"
    );
}

#[test]
fn parts_are_cleaned() {
    let marked = |part: &str, max_bytes: usize| format!("{part}={max_bytes}");
    let photo = photo("c:d.JPG", "2008-06-14 153012");
    assert_eq!(
        photo_path("a/b", &photo, &marked),
        "a/b=60/2008-06-14 153012 c:d=80 ~1a2b3c4d.jpg"
    );
}

#[test]
fn the_json_is_camel_case() {
    let json = r#"{"albums":[{"id":"a","name":"Y2","photos":[{"id":"p","name":"n.jpg","taken":"","size":3,"rev":"3-1"}]}],"pending":1,"failed":["ph-x"]}"#;
    let read: Photos = serde_json::from_str(json).expect("json");
    let expected = Photos {
        albums: vec![Album {
            id: "a".to_string(),
            name: "Y2".to_string(),
            photos: vec![Photo {
                id: "p".to_string(),
                name: "n.jpg".to_string(),
                taken: String::new(),
                size: 3,
                rev: "3-1".to_string(),
            }],
        }],
        pending: 1,
        failed: vec!["ph-x".to_string()],
    };
    assert_eq!(read, expected);
}
