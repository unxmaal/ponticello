use plist::Value;
use ponticello_bridge::volumes::{device_from_df, uuid_from_plist, Diskutil, Volumes};

const UUID: &str = "11111111-2222-3333-4444-555555555555";
const DF_HEADER: &str = "Filesystem 512-blocks Used Available Capacity Mounted on";

fn plist_with(key: &str, value: &str) -> Vec<u8> {
    let mut dict = plist::Dictionary::new();
    dict.insert(key.to_string(), Value::String(value.to_string()));
    let mut out = Vec::new();
    plist::to_writer_xml(&mut out, &Value::Dictionary(dict)).expect("plist writes");
    out
}

#[test]
fn uuid_is_read() {
    assert_eq!(
        uuid_from_plist(&plist_with("VolumeUUID", UUID)),
        Some(UUID.to_string())
    );
}

#[test]
fn no_uuid_is_none() {
    assert_eq!(uuid_from_plist(&plist_with("VolumeName", "T7")), None);
}

#[test]
fn rubbish_is_none() {
    assert_eq!(uuid_from_plist(b"not a plist"), None);
}

#[test]
fn the_device_is_read() {
    let text =
        format!("{DF_HEADER}\n/dev/disk11s1 1953115488 967499248 985211656 50% /Volumes/MUSIC\n");
    assert_eq!(device_from_df(&text), Some("/dev/disk11s1".to_string()));
}

#[test]
fn a_network_share_has_no_device() {
    let text = format!(
        "{DF_HEADER}\n//user@host/Media 1953115488 967499248 985211656 50% /Volumes/MUSIC2\n"
    );
    assert_eq!(device_from_df(&text), None);
}

#[test]
fn a_folder_inside_a_volume_has_a_uuid() {
    let dir = tempfile::tempdir().expect("temp dir");
    let inside = dir.path().join("folder");
    std::fs::create_dir(&inside).expect("folder");
    let outer = Diskutil.uuid(dir.path()).expect("uuid of the temp dir");
    let inner = Diskutil.uuid(&inside).expect("uuid of the folder");
    assert!(!outer.is_empty());
    assert_eq!(outer, inner);
}
