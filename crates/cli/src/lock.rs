//! File locks under `.crucible.cache/locks`: a second Crucible run in the
//! same workspace waits for the first to finish a test file (and then reuses
//! its result cache entry if the inputs still match) instead of running the
//! same file twice at once. Locks are atomic `create_new` files; a crashed
//! holder's lock is stale after `STALE` and removed by the next waiter.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::cache;

/// A lock older than this with no release is treated as a crashed holder.
const STALE: Duration = Duration::from_secs(600);

/// Held while a test file runs; removed on drop.
pub struct Lock {
    path: PathBuf,
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Takes the lock named `key` (a file path, usually). Waits until acquired,
/// `timeout` elapses (None returns), or the lock is stale and reclaimed.
pub fn acquire(
    cache_dir: &Path,
    key: &str,
    timeout: Option<Duration>,
) -> Result<Option<Lock>, String> {
    let dir = cache_dir.join("locks");
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join(format!("{}.lock", cache::sha256::hex(key.as_bytes())));
    let deadline = timeout.map(|seconds| Instant::now() + seconds);
    loop {
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                let _ = writeln!(file, "{}\n{}", std::process::id(), cache::WRITER);
                return Ok(Some(Lock { path }));
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                if stale(&path) {
                    let _ = fs::remove_file(&path);
                    continue;
                }
                if let Some(deadline) = deadline
                    && Instant::now() >= deadline
                {
                    return Ok(None);
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(error) => return Err(format!("{}: {error}", path.display())),
        }
    }
}

fn stale(path: &Path) -> bool {
    fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|modified| SystemTime::now().duration_since(modified).ok())
        .is_some_and(|age| age > STALE)
}
