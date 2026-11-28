use crate::error::AppResult;
use crate::persistence::Database;
use crate::semantic::SemanticService;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

pub struct AppState {
    pub db: Mutex<Database>,
    pub semantic: SemanticService,
    pub git_locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
}

impl AppState {
    pub fn new(db_path: PathBuf) -> AppResult<Self> {
        let db = Database::open(&db_path)?;
        Ok(Self {
            db: Mutex::new(db),
            semantic: SemanticService::new(),
            git_locks: Mutex::new(HashMap::new()),
        })
    }

    pub fn with_repo_lock<F, T>(&self, repo_path: &str, f: F) -> AppResult<T>
    where
        F: FnOnce() -> AppResult<T>,
    {
        let lock = {
            let mut map = self.git_locks.lock();
            map.entry(repo_path.to_string())
                .or_insert_with(|| Arc::new(Mutex::new(())))
                .clone()
        };
        let _guard = lock.lock();
        f()
    }
}

pub fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339()
}
