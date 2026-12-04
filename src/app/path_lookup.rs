//! Filesystem lookups that never block the shell.
//!
//! `stat` on an unresponsive network or FUSE mount can hang indefinitely, so
//! the shell process never makes the call itself. A forked helper does, and
//! streams results back. If it stops answering it is killed and abandoned,
//! without ever waiting on it (it may be in uninterruptible sleep).

use crate::subshell_ipc::{IpcStatus, SubshellHandle, spawn_subshell_streaming};
use nix::sys::wait::{WaitPidFlag, WaitStatus, waitpid};
use nix::unistd::Pid;
use ratatui::style::Style;
use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::time::{Duration, Instant};

/// What a path in the buffer refers to on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum PathKind {
    /// Regular file without any special permission bits.
    File,
    /// Regular file that is executable.
    Executable,
    Setuid,
    Setgid,
    Directory,
    /// Directory with the sticky bit (e.g. `/tmp`).
    StickyDirectory,
    /// Symlink whose target exists.
    Symlink,
    /// Symlink whose target does not exist.
    BrokenSymlink,
    Fifo,
    Socket,
    CharDevice,
    BlockDevice,
    /// An `http(s)://` URL. Never looked up on disk.
    Url,
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct PathInfo {
    pub kind: PathKind,
    /// Style derived from `$LS_COLORS`.
    pub ls_style: Option<Style>,
}

/// Longest a redraw waits for a new helper, so local paths do not flicker.
const FIRST_WAIT: Duration = Duration::from_millis(15);
/// A helper silent for this long is considered hung.
const HELPER_TIMEOUT: Duration = Duration::from_secs(1);
const TTL: Duration = Duration::from_secs(1);
const HUNG_TTL: Duration = Duration::from_secs(30);
const MAX_ENTRIES: usize = 512;
/// Stop starting helpers while this many killed ones have not exited.
const MAX_UNREAPED: usize = 4;

type Reply = (Vec<u8>, Option<PathInfo>);
pub(crate) type StatFn = fn(&std::ffi::OsStr) -> Option<PathInfo>;

struct Entry {
    checked_at: Instant,
    info: Option<PathInfo>,
}

struct Helper {
    handle: SubshellHandle<Reply>,
    pending: VecDeque<OsString>,
    last_reply: Instant,
}

pub(crate) struct Lookups {
    stat: StatFn,
    cache: HashMap<OsString, Entry>,
    wanted: Vec<OsString>,
    helper: Option<Helper>,
    /// Paths that hung a helper: when, and which process.
    hung: HashMap<OsString, (Instant, Pid)>,
    unreaped: Vec<Pid>,
}

impl Lookups {
    pub(crate) fn new(stat: StatFn) -> Self {
        Self {
            stat,
            cache: HashMap::new(),
            wanted: Vec::new(),
            helper: None,
            hung: HashMap::new(),
            unreaped: Vec::new(),
        }
    }

    /// Queue a lookup unless a fresh result is already known.
    pub(crate) fn request(&mut self, key: &OsString) {
        let fresh = self
            .cache
            .get(key)
            .is_some_and(|e| e.checked_at.elapsed() < TTL);
        let hung = self
            .hung
            .get(key)
            .is_some_and(|(at, pid)| at.elapsed() < HUNG_TTL || self.unreaped.contains(pid));
        let queued = self.wanted.contains(key)
            || self
                .helper
                .as_ref()
                .is_some_and(|h| h.pending.contains(key));
        if !fresh && !hung && !queued && self.wanted.len() < MAX_ENTRIES {
            self.wanted.push(key.clone());
        }
    }

    /// Last known result, which may be slightly stale while being refreshed.
    pub(crate) fn cached(&self, key: &OsString) -> Option<PathInfo> {
        self.cache.get(key).and_then(|e| e.info)
    }

    /// Start a helper for queued lookups and give it a moment to answer.
    pub(crate) fn flush(&mut self) -> bool {
        let mut changed = self.collect(Duration::ZERO);
        if self.start() {
            changed |= self.collect(FIRST_WAIT);
        }
        changed
    }

    /// Collect late results without waiting. True if anything changed.
    pub(crate) fn poll(&mut self) -> bool {
        let changed = self.collect(Duration::ZERO);
        self.start();
        changed
    }

    /// Forget results, since the previous command may have changed the
    /// filesystem. Hung paths are remembered.
    pub(crate) fn clear(&mut self) {
        self.cache.clear();
        self.wanted.clear();
        if let Some(helper) = self.helper.take() {
            self.unreaped.push(helper.handle.abandon());
        }
        self.reap();
    }

    fn reap(&mut self) {
        // `Err` means bash has already reaped it.
        self.unreaped.retain(|&pid| {
            matches!(
                waitpid(pid, Some(WaitPidFlag::WNOHANG)),
                Ok(WaitStatus::StillAlive)
            )
        });
    }

    fn start(&mut self) -> bool {
        if self.helper.is_some() || self.wanted.is_empty() {
            return false;
        }
        self.reap();
        if self.unreaped.len() >= MAX_UNREAPED {
            self.wanted.clear();
            return false;
        }
        // Read shell variables before forking.
        std::sync::LazyLock::force(&crate::ls_colors::LS_STYLES);
        let batch = std::mem::take(&mut self.wanted);
        let pending = batch.iter().cloned().collect();
        let stat = self.stat;
        let handle = spawn_subshell_streaming::<Reply, _>(move |tx| {
            for key in batch {
                let info = stat(&key);
                tx.send(&(key.as_bytes().to_vec(), info));
            }
        });
        self.helper = handle.map(|handle| Helper {
            handle,
            pending,
            last_reply: Instant::now(),
        });
        self.helper.is_some()
    }

    fn insert(&mut self, key: OsString, info: Option<PathInfo>) -> bool {
        let changed = self.cached(&key) != info;
        if self.cache.len() >= MAX_ENTRIES && !self.cache.contains_key(&key) {
            let oldest = self.cache.iter().min_by_key(|(_, e)| e.checked_at);
            if let Some(oldest) = oldest.map(|(k, _)| k.clone()) {
                self.cache.remove(&oldest);
            }
        }
        let checked_at = Instant::now();
        self.cache.insert(key, Entry { checked_at, info });
        changed
    }

    fn collect(&mut self, wait: Duration) -> bool {
        let Some(mut helper) = self.helper.take() else {
            return false;
        };
        let deadline = Instant::now() + wait;
        let mut changed = false;
        while !helper.pending.is_empty() {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let timeout_ms = remaining.as_millis().min(u16::MAX as u128) as u16;
            match helper.handle.receiver.poll_status_timeout(timeout_ms) {
                IpcStatus::Ready((key, info)) => {
                    let key = OsString::from_vec(key);
                    helper.pending.retain(|k| *k != key);
                    helper.last_reply = Instant::now();
                    self.hung.remove(&key);
                    changed |= self.insert(key, info);
                }
                IpcStatus::Disconnected => {
                    for key in std::mem::take(&mut helper.pending) {
                        changed |= self.insert(key, None);
                    }
                }
                IpcStatus::Empty if helper.last_reply.elapsed() >= HELPER_TIMEOUT => {
                    // The first unanswered path is the one that hung. The rest
                    // are requested again on the next redraw.
                    let pid = helper.handle.abandon();
                    self.unreaped.push(pid);
                    if let Some(key) = helper.pending.pop_front() {
                        log::warn!("Path lookup timed out for {:?}", key);
                        self.cache.remove(&key);
                        self.hung.insert(key, (Instant::now(), pid));
                    }
                    self.reap();
                    return true;
                }
                IpcStatus::Empty => {
                    self.helper = Some(helper);
                    return changed;
                }
            }
        }
        self.unreaped.push(helper.handle.abandon());
        self.reap();
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_fork::rusty_fork_test;

    fn fake_stat(key: &std::ffi::OsStr) -> Option<PathInfo> {
        if key == "hang" {
            std::thread::sleep(Duration::from_secs(60));
        }
        Some(PathInfo {
            kind: PathKind::File,
            ls_style: None,
        })
    }

    // Separate processes, since these fork.
    rusty_fork_test! {
        #[test]
        fn hung_lookup_never_blocks_the_caller() {
            let mut lookups = Lookups::new(fake_stat);
            let [hang, after]: [OsString; 2] = ["hang".into(), "after".into()];
            lookups.request(&hang);
            lookups.request(&after);
            let started = Instant::now();
            lookups.flush();
            assert!(started.elapsed() < Duration::from_millis(500));
            assert_eq!(lookups.cached(&hang), None);

            std::thread::sleep(HELPER_TIMEOUT);
            assert!(lookups.poll());
            // The hung path is not retried; the one queued behind it is.
            lookups.request(&hang);
            lookups.request(&after);
            assert_eq!(lookups.wanted, vec![after.clone()]);
            lookups.flush();
            while lookups.cached(&after).is_none() {
                assert!(started.elapsed() < Duration::from_secs(10));
                lookups.poll();
            }
        }
    }
}
