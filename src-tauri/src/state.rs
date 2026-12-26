use crate::coding::agents::recommender::ProjectSnapshot;
use crate::error::{AppError, AppResult};
use crate::persistence::{Database, OpenAiKeyStatus};
use parking_lot::Mutex;
use std::collections::{hash_map::Entry, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

const KEYCHAIN_SERVICE: &str = "onlyvibe";
const KEYCHAIN_ACCOUNT: &str = "openai_api_key";

pub struct AppState {
    pub db: Mutex<Database>,
    pub git_locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    /// Session cache of the OpenAI key (never serialized to the webview or SQLite).
    pub openai_key: Mutex<Option<String>>,
    /// Whether the key is currently backed by the OS keychain (vs. session-only).
    pub openai_key_in_keychain: Mutex<bool>,
    /// Use the OS keychain when available. Disabled by `ONLYVIBE_DISABLE_KEYCHAIN` and in tests.
    pub keychain_enabled: bool,
    /// Walk ids with a code-generation job in flight (coalesces duplicate requests).
    pub generation_inflight: Mutex<HashSet<String>>,
    /// One queue worker per walk. The value records a wake while that worker is running.
    queue_workers: Mutex<HashMap<String, bool>>,
    /// The project as it was when a walk's running build started, so new ideas need not wait for it.
    build_snapshots: Mutex<HashMap<String, Arc<ProjectSnapshot>>>,
    /// How often each walk's project changed outside OnlyVibe.
    outside_changes: Mutex<HashMap<String, u64>>,
}

/// Max concurrent code-generation jobs across walks.
pub const MAX_GENERATION_JOBS: usize = 2;

/// Shares a build's starting snapshot until the build ends.
pub struct BuildSnapshotGuard<'a> {
    state: &'a AppState,
    walk_id: String,
}

impl Drop for BuildSnapshotGuard<'_> {
    fn drop(&mut self) {
        self.state.build_snapshots.lock().remove(&self.walk_id);
    }
}

/// RAII slot for one in-flight generation job.
pub struct GenerationGuard<'a> {
    state: &'a AppState,
    walk_id: String,
}

impl Drop for GenerationGuard<'_> {
    fn drop(&mut self) {
        self.state.generation_inflight.lock().remove(&self.walk_id);
    }
}

impl AppState {
    pub fn new(db_path: PathBuf) -> AppResult<Self> {
        let db = Database::open(&db_path)?;
        Ok(Self {
            db: Mutex::new(db),
            git_locks: Mutex::new(HashMap::new()),
            openai_key: Mutex::new(None),
            openai_key_in_keychain: Mutex::new(false),
            keychain_enabled: std::env::var_os("ONLYVIBE_DISABLE_KEYCHAIN").is_none(),
            generation_inflight: Mutex::new(HashSet::new()),
            queue_workers: Mutex::new(HashMap::new()),
            build_snapshots: Mutex::new(HashMap::new()),
            outside_changes: Mutex::new(HashMap::new()),
        })
    }

    pub fn with_repo_lock<F, T>(&self, repo_path: &str, f: F) -> AppResult<T>
    where
        F: FnOnce() -> AppResult<T>,
    {
        let lock = self.repo_lock(repo_path);
        let _guard = lock.lock();
        f()
    }

    /// Run `f` under the repository lock, or return `None` if it stays busy for `wait`.
    pub fn try_with_repo_lock<F, T>(
        &self,
        repo_path: &str,
        wait: Duration,
        f: F,
    ) -> AppResult<Option<T>>
    where
        F: FnOnce() -> AppResult<T>,
    {
        let lock = self.repo_lock(repo_path);
        let Some(_guard) = lock.try_lock_for(wait) else {
            return Ok(None);
        };
        f().map(Some)
    }

    pub fn share_build_snapshot(
        &self,
        walk_id: &str,
        snapshot: ProjectSnapshot,
    ) -> BuildSnapshotGuard<'_> {
        self.build_snapshots
            .lock()
            .insert(walk_id.to_string(), Arc::new(snapshot));
        BuildSnapshotGuard {
            state: self,
            walk_id: walk_id.to_string(),
        }
    }

    pub fn build_snapshot(&self, walk_id: &str) -> Option<Arc<ProjectSnapshot>> {
        self.build_snapshots.lock().get(walk_id).cloned()
    }

    pub fn note_outside_change(&self, walk_id: &str) {
        *self
            .outside_changes
            .lock()
            .entry(walk_id.to_string())
            .or_default() += 1;
    }

    pub fn outside_changes(&self, walk_id: &str) -> u64 {
        self.outside_changes
            .lock()
            .get(walk_id)
            .copied()
            .unwrap_or_default()
    }

    fn repo_lock(&self, repo_path: &str) -> Arc<Mutex<()>> {
        self.git_locks
            .lock()
            .entry(repo_path.to_string())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    }

    pub fn request_queue_worker(&self, walk_id: &str) -> bool {
        match self.queue_workers.lock().entry(walk_id.to_string()) {
            Entry::Occupied(mut worker) => {
                *worker.get_mut() = true;
                false
            }
            Entry::Vacant(worker) => {
                worker.insert(false);
                true
            }
        }
    }

    /// Check for a new request and release the worker slot atomically.
    pub fn queue_worker_requested_again(&self, walk_id: &str) -> bool {
        let mut workers = self.queue_workers.lock();
        if let Some(wake @ true) = workers.get_mut(walk_id) {
            *wake = false;
            return true;
        }
        workers.remove(walk_id);
        false
    }

    /// Claim the single in-flight generation slot for a walk (None when busy or at global cap).
    pub fn try_begin_generation(&self, walk_id: &str) -> Option<GenerationGuard<'_>> {
        let mut set = self.generation_inflight.lock();
        if set.contains(walk_id) || set.len() >= MAX_GENERATION_JOBS {
            return None;
        }
        set.insert(walk_id.to_string());
        Some(GenerationGuard {
            state: self,
            walk_id: walk_id.to_string(),
        })
    }

    // ------------------------------------------------------------------ OpenAI key handling

    fn keychain_entry() -> Option<keyring::Entry> {
        keyring::Entry::new(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT).ok()
    }

    fn keychain_read(&self) -> Option<String> {
        if !self.keychain_enabled {
            return None;
        }
        Self::keychain_entry()?
            .get_password()
            .ok()
            .filter(|k| !k.trim().is_empty())
    }

    /// Store in the keychain and verify by reading back (a mock/unavailable store fails this).
    fn keychain_write(&self, key: &str) -> bool {
        if !self.keychain_enabled {
            return false;
        }
        let Some(entry) = Self::keychain_entry() else {
            return false;
        };
        if entry.set_password(key).is_err() {
            return false;
        }
        match Self::keychain_entry().and_then(|e| e.get_password().ok()) {
            Some(read) => read == key,
            None => false,
        }
    }

    fn keychain_delete(&self) {
        if !self.keychain_enabled {
            return;
        }
        if let Some(entry) = Self::keychain_entry() {
            let _ = entry.delete_credential();
        }
    }

    /// Resolve the key: session cache, then keychain, then one-time migration of the legacy
    /// plaintext SQLite setting (which is deleted afterwards). Never holds the DB lock over
    /// keychain IO.
    fn resolve_openai_key(&self) -> Option<String> {
        if let Some(key) = self.openai_key.lock().clone() {
            return Some(key);
        }
        if let Some(key) = self.keychain_read() {
            *self.openai_key.lock() = Some(key.clone());
            *self.openai_key_in_keychain.lock() = true;
            return Some(key);
        }
        let legacy = {
            let db = self.db.lock();
            db.get_setting(Database::SETTING_OPENAI_API_KEY)
                .ok()
                .flatten()
        };
        let legacy = legacy
            .map(|k| k.trim().to_string())
            .filter(|k| !k.is_empty());
        if let Some(key) = legacy {
            let stored = self.keychain_write(&key);
            *self.openai_key.lock() = Some(key.clone());
            *self.openai_key_in_keychain.lock() = stored;
            let db = self.db.lock();
            let _ = db.delete_setting(Database::SETTING_OPENAI_API_KEY);
            return Some(key);
        }
        // Remove any blank leftover.
        let db = self.db.lock();
        let _ = db.delete_setting(Database::SETTING_OPENAI_API_KEY);
        None
    }

    /// The raw key for backend use only (e.g. the generation worker).
    pub fn get_openai_key(&self) -> Option<String> {
        self.resolve_openai_key()
    }

    pub fn openai_key_status(&self) -> OpenAiKeyStatus {
        match self.resolve_openai_key() {
            Some(key) => {
                let storage = if *self.openai_key_in_keychain.lock() {
                    "keychain"
                } else {
                    "session"
                };
                OpenAiKeyStatus::for_key(&key, storage)
            }
            None => OpenAiKeyStatus::none(),
        }
    }

    pub fn set_openai_key(&self, key: &str) -> AppResult<OpenAiKeyStatus> {
        let key = key.trim();
        if key.is_empty() {
            return Err(AppError::msg("OpenAI API key cannot be empty"));
        }
        let stored = self.keychain_write(key);
        *self.openai_key.lock() = Some(key.to_string());
        *self.openai_key_in_keychain.lock() = stored;
        {
            let db = self.db.lock();
            db.delete_setting(Database::SETTING_OPENAI_API_KEY)?;
        }
        Ok(self.openai_key_status())
    }

    pub fn clear_openai_key(&self) -> AppResult<OpenAiKeyStatus> {
        self.keychain_delete();
        *self.openai_key.lock() = None;
        *self.openai_key_in_keychain.lock() = false;
        {
            let db = self.db.lock();
            db.delete_setting(Database::SETTING_OPENAI_API_KEY)?;
        }
        Ok(OpenAiKeyStatus::none())
    }
}

pub fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> (tempfile::TempDir, AppState) {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AppState::new(dir.path().join("t.db")).unwrap();
        st.keychain_enabled = false; // never touch the real OS keychain in tests
        (dir, st)
    }

    #[test]
    fn queue_wake_during_drain_is_kept_for_another_pass() {
        let (_dir, state) = state();
        assert!(state.request_queue_worker("walk"));
        assert!(!state.request_queue_worker("walk"));
        assert!(state.queue_worker_requested_again("walk"));
        assert!(!state.queue_worker_requested_again("walk"));
        assert!(state.request_queue_worker("walk"));
    }

    #[test]
    fn plaintext_key_is_migrated_once_and_removed_from_sqlite() {
        let (_dir, st) = state();
        let legacy = "sk-legacy-plaintext-key-123456";
        st.db
            .lock()
            .set_setting(Database::SETTING_OPENAI_API_KEY, legacy)
            .unwrap();
        let status = st.openai_key_status();
        assert!(status.configured);
        assert_eq!(status.storage.as_deref(), Some("session"));
        let hint = status.hint.unwrap();
        assert!(hint.ends_with("3456") && !hint.contains("legacy"));
        assert!(st
            .db
            .lock()
            .get_setting(Database::SETTING_OPENAI_API_KEY)
            .unwrap()
            .is_none());
        // Still usable by the backend afterwards.
        assert_eq!(st.get_openai_key().as_deref(), Some(legacy));
    }

    #[test]
    fn set_and_clear_never_write_the_key_to_sqlite() {
        let (_dir, st) = state();
        let status = st.set_openai_key("sk-new-secret-key-abcdefgh").unwrap();
        assert!(status.configured);
        assert!(status.hint.unwrap().ends_with("efgh"));
        assert!(st
            .db
            .lock()
            .get_setting(Database::SETTING_OPENAI_API_KEY)
            .unwrap()
            .is_none());
        assert!(!st.clear_openai_key().unwrap().configured);
        assert!(st.get_openai_key().is_none());
    }

    #[test]
    fn generation_slots_coalesce_per_walk_and_cap_globally() {
        let (_dir, st) = state();
        let a = st.try_begin_generation("w1").expect("first slot");
        assert!(st.try_begin_generation("w1").is_none());
        let _b = st.try_begin_generation("w2").expect("second walk");
        assert!(st.try_begin_generation("w3").is_none());
        drop(a);
        assert!(st.try_begin_generation("w3").is_some());
    }
}
