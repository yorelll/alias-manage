use crate::error::AliasError;
use fs4::fs_std::FileExt;
use std::{
    fs::{self, File, OpenOptions},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

pub struct FileLock {
    file: File,
    path: PathBuf,
    remove_on_drop: bool,
}

impl FileLock {
    pub fn acquire(path: impl AsRef<Path>, timeout: Duration) -> Result<Self, AliasError> {
        Self::acquire_inner(path.as_ref(), timeout, true)
    }

    /// Like [`FileLock::acquire`], but keeps the lock file on disk after the
    /// lock is released. Deleting a lock file while another process is waiting
    /// on it lets a third process create a fresh file and hold a second lock
    /// at the same time. Coordination files for long-lived resources (such as
    /// the database open lock) must therefore never be unlinked.
    pub fn acquire_persistent(
        path: impl AsRef<Path>,
        timeout: Duration,
    ) -> Result<Self, AliasError> {
        Self::acquire_inner(path.as_ref(), timeout, false)
    }

    fn acquire_inner(
        path: &Path,
        timeout: Duration,
        remove_on_drop: bool,
    ) -> Result<Self, AliasError> {
        let path = path.to_path_buf();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)?;
        let started = Instant::now();
        loop {
            match file.try_lock_exclusive() {
                Ok(true) => {
                    file.set_len(0)?;
                    let owner = format!(
                        "pid={}\nstarted_at={}\n",
                        std::process::id(),
                        chrono::Utc::now().to_rfc3339()
                    );
                    std::io::Write::write_all(&mut &file, owner.as_bytes())?;
                    file.sync_all()?;
                    return Ok(Self {
                        file,
                        path,
                        remove_on_drop,
                    });
                }
                Ok(false) if started.elapsed() >= timeout => return Err(AliasError::LockTimeout),
                Ok(false) => thread::sleep(Duration::from_millis(25)),
                Err(_) if started.elapsed() >= timeout => return Err(AliasError::LockTimeout),
                Err(_) => thread::sleep(Duration::from_millis(25)),
            }
        }
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
        if self.remove_on_drop {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_writes_owner_and_second_lock_times_out() {
        let path = std::env::temp_dir().join(format!("aliasmgr-lock-{}.lock", std::process::id()));
        let first = FileLock::acquire(&path, Duration::from_millis(100)).unwrap();
        let mut content = String::new();
        let mut file = first.file.try_clone().unwrap();
        std::io::Seek::seek(&mut file, std::io::SeekFrom::Start(0)).unwrap();
        std::io::Read::read_to_string(&mut file, &mut content).unwrap();
        assert!(content.contains("pid="));
        assert!(matches!(
            FileLock::acquire(&path, Duration::from_millis(25)),
            Err(AliasError::LockTimeout)
        ));
        drop(first);
        assert!(!path.exists());
    }

    #[test]
    fn persistent_lock_keeps_file_and_can_be_reacquired() {
        let path = std::env::temp_dir().join(format!(
            "aliasmgr-lock-persistent-{}.lock",
            std::process::id()
        ));
        let _ = fs::remove_file(&path);
        let first = FileLock::acquire_persistent(&path, Duration::from_millis(100)).unwrap();
        assert!(matches!(
            FileLock::acquire_persistent(&path, Duration::from_millis(25)),
            Err(AliasError::LockTimeout)
        ));
        drop(first);
        assert!(
            path.exists(),
            "persistent lock files must never be unlinked while waiters may hold them"
        );
        let second = FileLock::acquire_persistent(&path, Duration::from_millis(100)).unwrap();
        drop(second);
        assert!(path.exists());
        let _ = fs::remove_file(&path);
    }
}
