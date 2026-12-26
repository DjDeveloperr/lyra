//! Persistent playback session and recently played history.
//!
//! Saves the last playing track, playback position, queue (with shuffle & repeat), and a bounded
//! list of recently played songs to `~/.local/state/lyra/playback-session.json` using owner-only
//! (`0700` dir / `0600` file) atomic temp-file + rename writes. Tests, `--mock`, and headless runs
//! stay strictly in-memory so they never touch user state.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use lyra_core::Track;
use serde::{Deserialize, Serialize};

use crate::queue::QueueSnapshot;

const STORE_VERSION: u32 = 1;
pub const MAX_HISTORY: usize = 100;

static SESSION_WRITE_LOCK: Mutex<()> = Mutex::new(());
static SESSION_WRITE_GEN: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub track: Track,
    /// Unix timestamp in seconds when playback of this entry started.
    pub played_at: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionStore {
    pub version: u32,
    pub queue: Option<QueueSnapshot>,
    pub position_ms: u64,
    pub history: Vec<HistoryEntry>,
}

impl Default for SessionStore {
    fn default() -> Self {
        Self {
            version: STORE_VERSION,
            queue: None,
            position_ms: 0,
            history: Vec::new(),
        }
    }
}

pub fn default_session_path() -> Option<PathBuf> {
    let base = dirs::state_dir()
        .or_else(dirs::data_local_dir)
        .or_else(dirs::config_dir)?;
    Some(base.join("lyra").join("playback-session.json"))
}

fn create_private_temp(parent: &Path, stem: &str) -> io::Result<(PathBuf, std::fs::File)> {
    let pid = std::process::id();
    for attempt in 0u32..32 {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp = parent.join(format!("{stem}.{pid}.{nanos}.{attempt}.tmp"));
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&tmp) {
            Ok(file) => return Ok((tmp, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not allocate unique temp file for playback session",
    ))
}

pub fn write_session_atomic(path: &Path, store: &SessionStore) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "session path has no parent"))?;
    crate::account::ensure_private_dir(parent)?;
    let bytes = serde_json::to_vec(store)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    let (tmp, mut file) = create_private_temp(parent, ".playback-session.json")?;
    let res = (|| -> io::Result<()> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, path)?;
        Ok(())
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

pub fn write_background_snapshot(path: &Path, store: &SessionStore, epoch: u64) {
    let _guard = SESSION_WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if epoch < SESSION_WRITE_GEN.load(Ordering::Acquire) {
        return;
    }
    if let Err(err) = write_session_atomic(path, store) {
        log::warn!("playback_session: couldn't save playback session: {err}");
    }
}

pub fn flush_background_writes() {
    let _guard = SESSION_WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
}

#[derive(Clone, Debug)]
pub struct PlaybackSession {
    path: Option<PathBuf>,
    store: SessionStore,
    dirty: bool,
}

impl Default for PlaybackSession {
    fn default() -> Self {
        Self::in_memory()
    }
}

impl PlaybackSession {
    pub fn in_memory() -> Self {
        Self {
            path: None,
            store: SessionStore::default(),
            dirty: false,
        }
    }

    pub fn load_default() -> Self {
        match default_session_path() {
            Some(path) => Self::load_from(path),
            None => Self::in_memory(),
        }
    }

    pub fn load_from(path: PathBuf) -> Self {
        let mut store = match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<SessionStore>(&bytes) {
                Ok(mut loaded) => {
                    loaded.history.truncate(MAX_HISTORY);
                    loaded
                }
                Err(err) => {
                    let bak = crate::duplicates::backup_corrupt_file(&path, true);
                    log::warn!(
                        "playback_session: could not parse {}: {err} (backup: {:?})",
                        path.display(),
                        bak
                    );
                    SessionStore::default()
                }
            },
            Err(err) if err.kind() == io::ErrorKind::NotFound => SessionStore::default(),
            Err(err) => {
                log::warn!("playback_session: couldn't read {}: {err}", path.display());
                SessionStore::default()
            }
        };
        store.version = STORE_VERSION;
        Self {
            path: Some(path),
            store,
            dirty: false,
        }
    }

    pub fn queue(&self) -> Option<&QueueSnapshot> {
        self.store.queue.as_ref()
    }

    pub fn position_ms(&self) -> u64 {
        self.store.position_ms
    }

    pub fn history(&self) -> &[HistoryEntry] {
        &self.store.history
    }

    /// Records a track at the top of playing history (newest first). Consecutive plays of the
    /// same track ID update the top entry in place rather than duplicating it.
    pub fn record_history(&mut self, track: &Track, unix_secs: u64) {
        if track.id.trim().is_empty() || !track.playable() {
            return;
        }
        if let Some(top) = self.store.history.first_mut()
            && top.track.id == track.id
        {
            top.track = track.clone();
            top.played_at = unix_secs;
            self.dirty = true;
            return;
        }
        self.store.history.insert(
            0,
            HistoryEntry {
                track: track.clone(),
                played_at: unix_secs,
            },
        );
        self.store.history.truncate(MAX_HISTORY);
        self.dirty = true;
    }

    pub fn clear_history(&mut self) {
        if !self.store.history.is_empty() {
            self.store.history.clear();
            self.dirty = true;
        }
    }

    pub fn update_playback(&mut self, queue: Option<QueueSnapshot>, position_ms: u64) {
        if self.store.queue == queue && self.store.position_ms == position_ms {
            return;
        }
        self.store.queue = queue;
        self.store.position_ms = position_ms;
        self.dirty = true;
    }

    pub fn take_background_save(&mut self) -> Option<(PathBuf, SessionStore, u64)> {
        if !self.dirty {
            return None;
        }
        let path = self.path.clone()?;
        self.dirty = false;
        let epoch = SESSION_WRITE_GEN.fetch_add(1, Ordering::AcqRel) + 1;
        Some((path, self.store.clone(), epoch))
    }

    pub fn flush(&mut self) {
        if let Some(path) = self.path.clone()
            && self.dirty
        {
            self.dirty = false;
            let epoch = SESSION_WRITE_GEN.fetch_add(1, Ordering::AcqRel) + 1;
            let _guard = SESSION_WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            if epoch >= SESSION_WRITE_GEN.load(Ordering::Acquire)
                && let Err(err) = write_session_atomic(&path, &self.store)
            {
                log::warn!("playback_session: couldn't flush playback session: {err}");
            }
            return;
        }
        flush_background_writes();
    }
}

/// Compact human-friendly relative timestamp for Playing History rows.
pub fn format_relative_time(played_at: u64, now_unix: u64) -> String {
    if played_at == 0 || now_unix == 0 {
        return String::new();
    }
    let delta = now_unix.saturating_sub(played_at);
    if delta < 60 {
        "Just now".into()
    } else if delta < 3_600 {
        format!("{}m ago", delta / 60)
    } else if delta < 86_400 {
        format!("{}h ago", delta / 3_600)
    } else if delta < 7 * 86_400 {
        format!("{}d ago", delta / 86_400)
    } else {
        format!("{}w ago", delta / (7 * 86_400))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue::{Queue, Repeat, Start};

    fn sample_track(id: &str, title: &str) -> Track {
        Track {
            id: id.into(),
            title: title.into(),
            artist: "Artist".into(),
            duration_ms: 210_000,
            ..Track::default()
        }
    }

    #[test]
    fn playback_session_round_trips_queue_position_and_history() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("playback-session.json");

        let mut q = Queue::default();
        let tracks = vec![
            sample_track("t1", "First"),
            sample_track("t2", "Second"),
            sample_track("t3", "Third"),
        ];
        assert!(q.set(tracks, Start::Track(1)));
        q.repeat = Repeat::All;

        let mut session = PlaybackSession::load_from(path.clone());
        session.record_history(&sample_track("t1", "First"), 1_000);
        session.record_history(&sample_track("t2", "Second"), 1_200);
        // Re-recording the same top track refreshes timestamp without duplicating.
        session.record_history(&sample_track("t2", "Second"), 1_250);
        session.update_playback(q.snapshot(), 84_500);
        session.flush();

        let loaded = PlaybackSession::load_from(path);
        assert_eq!(loaded.position_ms(), 84_500);
        assert_eq!(loaded.history().len(), 2);
        assert_eq!(loaded.history()[0].track.id, "t2");
        assert_eq!(loaded.history()[0].played_at, 1_250);
        assert_eq!(loaded.history()[1].track.id, "t1");

        let mut restored_q = Queue::default();
        assert!(restored_q.restore(loaded.queue().cloned().unwrap()));
        assert_eq!(restored_q.current().unwrap().id, "t2");
        assert_eq!(restored_q.repeat(), Repeat::All);
        assert_eq!(restored_q.remaining(), 1);
    }

    #[test]
    fn history_is_capped_and_clearable() {
        let mut session = PlaybackSession::in_memory();
        for i in 0..(MAX_HISTORY + 25) {
            session.record_history(&sample_track(&format!("t-{i}"), "Song"), i as u64 + 1);
        }
        assert_eq!(session.history().len(), MAX_HISTORY);
        assert_eq!(
            session.history()[0].track.id,
            format!("t-{}", MAX_HISTORY + 24)
        );
        session.clear_history();
        assert!(session.history().is_empty());
    }
}
