//! Process lock compatible with Python's flock / Windows file-region lock.
use fs2::FileExt;
use std::{
    fs::{File, OpenOptions},
    io,
    path::Path,
};

pub struct InstanceLock {
    _file: File,
}

impl InstanceLock {
    pub fn acquire(path: &Path) -> io::Result<Self> {
        // The parent state directory must already exist and be private.
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        file.try_lock_exclusive()?;
        Ok(Self { _file: file })
    }
}
