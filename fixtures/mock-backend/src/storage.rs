use super::valid_resident;
use serde_json::Value;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind, Read, Seek, Write},
    time::Duration,
};

const PATH: &str = "resident.json";
const LIMIT: u64 = 65536;

fn read(file: &File) -> io::Result<Value> {
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    let invalid = || io::Error::from(ErrorKind::InvalidData);
    if bytes.len() as u64 > LIMIT {
        return Err(invalid());
    }
    let value: Value = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    // This private file is always written by save(). Require its exact encoding,
    // so a duplicate member cannot silently replace a previous value.
    if serde_json::to_vec(&value)? != bytes || !(value.is_null() || valid_resident(&value)) {
        return Err(invalid());
    }
    Ok(value)
}

pub fn verified_empty() -> bool {
    match fs::symlink_metadata(PATH) {
        Ok(meta) if meta.is_file() => File::open(PATH).is_ok_and(|file| {
            file.try_lock_shared().is_ok() && read(&file).is_ok_and(|v| v.is_null())
        }),
        Err(e) => e.kind() == ErrorKind::NotFound,
        _ => false,
    }
}

pub fn open() -> io::Result<(File, Value)> {
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    match options.create_new(true).open(PATH) {
        Ok(mut file) => {
            file.try_lock()?;
            save(&mut file, &Value::Null)?;
            Ok((file, Value::Null))
        }
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            if !fs::symlink_metadata(PATH)?.is_file() {
                return Err(ErrorKind::InvalidData.into());
            }
            let file = options.create_new(false).open(PATH)?;
            file.try_lock()?;
            let resident = read(&file)?;
            Ok((file, resident))
        }
        Err(e) => Err(e),
    }
}

pub fn save(file: &mut File, resident: &Value) -> io::Result<()> {
    let bytes = serde_json::to_vec(resident)?;
    if bytes.len() as u64 > LIMIT || !(resident.is_null() || valid_resident(resident)) {
        return Err(ErrorKind::InvalidData.into());
    }
    file.rewind()?;
    file.set_len(0)?;
    file.write_all(&bytes)?;
    file.sync_all()
}

pub fn pause(method: &str) -> io::Result<()> {
    fs::write("paused.txt", method)?;
    std::thread::sleep(Duration::from_secs(2));
    std::process::exit(19);
}
