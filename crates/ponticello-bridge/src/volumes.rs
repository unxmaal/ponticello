use crate::roots::RootError;
use std::path::Path;
use std::process::Command;

pub trait Volumes: Send + Sync {
    fn uuid(&self, path: &Path) -> Result<String, RootError>;
}

pub fn uuid_from_plist(plist: &[u8]) -> Option<String> {
    let value: plist::Value = plist::from_bytes(plist).ok()?;
    let uuid = value.as_dictionary()?.get("VolumeUUID")?.as_string()?;
    Some(uuid.to_owned())
}

// The second line of `df -P` starts with the device; a network share has none.
pub fn device_from_df(output: &str) -> Option<String> {
    let device = output.lines().nth(1)?.split_whitespace().next()?;
    device.starts_with("/dev/").then(|| device.to_owned())
}

pub struct Diskutil;

impl Volumes for Diskutil {
    fn uuid(&self, path: &Path) -> Result<String, RootError> {
        let fail = || RootError::NotMounted(path.to_path_buf());
        let df = Command::new("/bin/df")
            .arg("-P")
            .arg(path)
            .output()
            .map_err(|_| fail())?;
        let device = device_from_df(&String::from_utf8_lossy(&df.stdout)).ok_or_else(fail)?;
        let info = Command::new("/usr/sbin/diskutil")
            .args(["info", "-plist", &device])
            .output()
            .map_err(|_| fail())?;
        uuid_from_plist(&info.stdout)
            .filter(|uuid| !uuid.is_empty())
            .ok_or_else(fail)
    }
}
