use crate::error::{AppError, AppResult};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

mod board;
mod coding;
pub mod models;

pub use models::*;

const WALK_COLUMNS: &str = "id, repository_id, seed, score, distance, position_x, position_y, position_z, created_at, updated_at, \
     mode, pinned_ref, expected_head, COALESCE(workspace_revision, 0), \
     COALESCE(consent_upload, 0), COALESCE(consent_apply, 0), COALESCE(consent_commit, 0), \
     COALESCE(coding_paused, 0), generation_status, recovery_status";

/// The stored mode plus the row. Only `coding` rows are ever returned to callers.
fn walk_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<(String, WalkRow)> {
    let mode: String = row.get(10)?;
    Ok((
        mode,
        WalkRow {
            id: row.get(0)?,
            repository_id: row.get(1)?,
            seed: row.get(2)?,
            score: row.get(3)?,
            distance: row.get(4)?,
            position_x: row.get(5)?,
            position_y: row.get(6)?,
            position_z: row.get(7)?,
            created_at: row.get(8)?,
            updated_at: row.get(9)?,
            pinned_ref: row.get(11)?,
            expected_head: row.get(12)?,
            workspace_revision: row.get(13)?,
            consent_upload: row.get::<_, i64>(14)? != 0,
            consent_apply: row.get::<_, i64>(15)? != 0,
            consent_commit: row.get::<_, i64>(16)? != 0,
            coding_paused: row.get::<_, i64>(17)? != 0,
            generation_status: row.get(18)?,
            recovery_status: row.get(19)?,
        },
    ))
}

/// Walk rows from before coding walks existed cannot be loaded; fail clearly instead.
fn require_coding(mode: String, walk: WalkRow) -> AppResult<WalkRow> {
    if mode == MODE_CODING {
        Ok(walk)
    } else {
        Err(AppError::UnsupportedWalk(walk.id))
    }
}

pub const SCHEMA_VERSION: i64 = 6;

pub struct Database {
    conn: Connection,
}

impl Database {
    pub fn open(path: &Path) -> AppResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        let db = Self { conn };
        db.backup_before_upgrade(path)?;
        db.migrate()?;
        Ok(db)
    }

    /// Current schema version (`PRAGMA user_version`).
    pub fn schema_version(&self) -> AppResult<i64> {
        Ok(self
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))?)
    }

    /// Copy an existing pre-coding database once before the additive upgrade runs.
    fn backup_before_upgrade(&self, path: &Path) -> AppResult<()> {
        if self.schema_version()? >= SCHEMA_VERSION {
            return Ok(());
        }
        let has_walks: bool = self.conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='walks'",
            [],
            |row| row.get::<_, i64>(0),
        )? > 0;
        if !has_walks {
            return Ok(());
        }
        let backup = path.with_extension("db.pre-coding.bak");
        if !backup.exists() {
            std::fs::copy(path, backup)?;
        }
        Ok(())
    }

    /// Versioned migrations, each applied once in order.
    fn migrate(&self) -> AppResult<()> {
        const MIGRATIONS: [(i64, &str); 6] = [
            (1, include_str!("../../migrations/001_init.sql")),
            (2, include_str!("../../migrations/002_coding.sql")),
            (
                3,
                include_str!("../../migrations/003_drop_text_walk_tables.sql"),
            ),
            (4, include_str!("../../migrations/004_agent_board.sql")),
            (5, include_str!("../../migrations/005_proposal_card.sql")),
            (6, include_str!("../../migrations/006_accepted_files.sql")),
        ];
        for (version, sql) in MIGRATIONS {
            if self.schema_version()? >= version {
                continue;
            }
            self.conn.execute_batch("BEGIN IMMEDIATE;")?;
            let result = self.conn.execute_batch(sql).and_then(|_| {
                self.conn
                    .execute_batch(&format!("PRAGMA user_version = {version};"))
            });
            match result {
                Ok(()) => self.conn.execute_batch("COMMIT;")?,
                Err(e) => {
                    let _ = self.conn.execute_batch("ROLLBACK;");
                    return Err(e.into());
                }
            }
        }
        Ok(())
    }

    pub fn upsert_repository(&self, repo: &RepositoryRow) -> AppResult<()> {
        self.conn.execute(
            "INSERT INTO repositories (id, path, branch, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(path) DO UPDATE SET
               branch=excluded.branch,
               updated_at=excluded.updated_at",
            params![
                repo.id,
                repo.path,
                repo.branch,
                repo.created_at,
                repo.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn get_repository_by_path(&self, path: &str) -> AppResult<Option<RepositoryRow>> {
        self.conn
            .query_row(
                "SELECT id, path, branch, created_at, updated_at
                 FROM repositories WHERE path = ?1",
                params![path],
                |row| {
                    Ok(RepositoryRow {
                        id: row.get(0)?,
                        path: row.get(1)?,
                        branch: row.get(2)?,
                        created_at: row.get(3)?,
                        updated_at: row.get(4)?,
                    })
                },
            )
            .optional()
            .map_err(AppError::from)
    }

    pub fn get_repository(&self, id: &str) -> AppResult<Option<RepositoryRow>> {
        self.conn
            .query_row(
                "SELECT id, path, branch, created_at, updated_at
                 FROM repositories WHERE id = ?1",
                params![id],
                |row| {
                    Ok(RepositoryRow {
                        id: row.get(0)?,
                        path: row.get(1)?,
                        branch: row.get(2)?,
                        created_at: row.get(3)?,
                        updated_at: row.get(4)?,
                    })
                },
            )
            .optional()
            .map_err(AppError::from)
    }

    pub fn list_walks_for_repo(&self, repository_id: &str) -> AppResult<Vec<WalkRow>> {
        let sql = format!(
            "SELECT {WALK_COLUMNS} FROM walks WHERE repository_id = ?1 AND mode = ?2 ORDER BY updated_at DESC"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params![repository_id, MODE_CODING], walk_from_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?.1);
        }
        Ok(out)
    }

    pub fn create_walk(&self, walk: &WalkRow) -> AppResult<()> {
        self.conn.execute(
            "INSERT INTO walks (id, repository_id, seed, score, distance, position_x, position_y, position_z, created_at, updated_at,
                                mode, pinned_ref, expected_head, workspace_revision, consent_upload, consent_apply, consent_commit,
                                coding_paused, generation_status, recovery_status)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20)",
            params![
                walk.id,
                walk.repository_id,
                walk.seed,
                walk.score,
                walk.distance,
                walk.position_x,
                walk.position_y,
                walk.position_z,
                walk.created_at,
                walk.updated_at,
                MODE_CODING,
                walk.pinned_ref,
                walk.expected_head,
                walk.workspace_revision,
                walk.consent_upload as i64,
                walk.consent_apply as i64,
                walk.consent_commit as i64,
                walk.coding_paused as i64,
                walk.generation_status,
                walk.recovery_status,
            ],
        )?;
        Ok(())
    }

    /// Load a walk. Rows that are not coding walks fail with [`AppError::UnsupportedWalk`].
    pub fn get_walk(&self, id: &str) -> AppResult<Option<WalkRow>> {
        let sql = format!("SELECT {WALK_COLUMNS} FROM walks WHERE id = ?1");
        self.conn
            .query_row(&sql, params![id], walk_from_row)
            .optional()?
            .map(|(mode, walk)| require_coding(mode, walk))
            .transpose()
    }

    pub fn save_walk_progress(
        &self,
        walk_id: &str,
        x: f64,
        y: f64,
        z: f64,
        distance: f64,
        updated_at: &str,
    ) -> AppResult<()> {
        self.conn.execute(
            "UPDATE walks SET position_x=?1, position_y=?2, position_z=?3, distance=?4, updated_at=?5 WHERE id=?6",
            params![x, y, z, distance, updated_at, walk_id],
        )?;
        Ok(())
    }

    pub fn upsert_chunk(&self, chunk: &ChunkRow) -> AppResult<()> {
        self.conn.execute(
            "INSERT INTO world_chunks (id, walk_id, chunk_x, chunk_z, generated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(walk_id, chunk_x, chunk_z) DO NOTHING",
            params![
                chunk.id,
                chunk.walk_id,
                chunk.chunk_x,
                chunk.chunk_z,
                chunk.generated_at
            ],
        )?;
        Ok(())
    }

    pub fn get_chunk(
        &self,
        walk_id: &str,
        chunk_x: i32,
        chunk_z: i32,
    ) -> AppResult<Option<ChunkRow>> {
        self.conn
            .query_row(
                "SELECT id, walk_id, chunk_x, chunk_z, generated_at FROM world_chunks
                 WHERE walk_id=?1 AND chunk_x=?2 AND chunk_z=?3",
                params![walk_id, chunk_x, chunk_z],
                |row| {
                    Ok(ChunkRow {
                        id: row.get(0)?,
                        walk_id: row.get(1)?,
                        chunk_x: row.get(2)?,
                        chunk_z: row.get(3)?,
                        generated_at: row.get(4)?,
                    })
                },
            )
            .optional()
            .map_err(AppError::from)
    }

    pub fn insert_object(&self, obj: &ObjectRow) -> AppResult<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO world_objects
             (id, walk_id, chunk_id, object_type, text, points, position_x, position_y, position_z, related_to, icon, command, status, collected)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
            params![
                obj.id,
                obj.walk_id,
                obj.chunk_id,
                obj.object_type,
                obj.text,
                obj.points,
                obj.position_x,
                obj.position_y,
                obj.position_z,
                obj.related_to,
                obj.icon,
                obj.command,
                obj.status,
                obj.collected as i64
            ],
        )?;
        Ok(())
    }

    pub fn objects_near(
        &self,
        walk_id: &str,
        x: f64,
        z: f64,
        radius: f64,
        include_queued: bool,
    ) -> AppResult<Vec<ObjectRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, walk_id, chunk_id, object_type, text, points, position_x, position_y, position_z, related_to, icon, command, status, collected
             FROM world_objects WHERE walk_id=?1",
        )?;
        let rows = stmt.query_map(params![walk_id], |row| {
            Ok(ObjectRow {
                id: row.get(0)?,
                walk_id: row.get(1)?,
                chunk_id: row.get(2)?,
                object_type: row.get(3)?,
                text: row.get(4)?,
                points: row.get(5)?,
                position_x: row.get(6)?,
                position_y: row.get(7)?,
                position_z: row.get(8)?,
                related_to: row.get(9)?,
                icon: row.get(10)?,
                command: row.get(11)?,
                status: row.get(12)?,
                collected: row.get::<_, i64>(13)? != 0,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            let obj = row?;
            let dx = obj.position_x - x;
            let dz = obj.position_z - z;
            let queued = matches!(
                obj.status.as_deref(),
                Some("queued" | "discussing" | "implementing")
            );
            if dx.hypot(dz) <= radius || (include_queued && queued) {
                out.push(obj);
            }
        }
        Ok(out)
    }

    pub fn get_object(&self, id: &str) -> AppResult<Option<ObjectRow>> {
        self.conn
            .query_row(
                "SELECT id, walk_id, chunk_id, object_type, text, points, position_x, position_y, position_z, related_to, icon, command, status, collected
                 FROM world_objects WHERE id=?1",
                params![id],
                |row| {
                    Ok(ObjectRow {
                        id: row.get(0)?,
                        walk_id: row.get(1)?,
                        chunk_id: row.get(2)?,
                        object_type: row.get(3)?,
                        text: row.get(4)?,
                        points: row.get(5)?,
                        position_x: row.get(6)?,
                        position_y: row.get(7)?,
                        position_z: row.get(8)?,
                        related_to: row.get(9)?,
                        icon: row.get(10)?,
                        command: row.get(11)?,
                        status: row.get(12)?,
                        collected: row.get::<_, i64>(13)? != 0,
                    })
                },
            )
            .optional()
            .map_err(AppError::from)
    }

    pub fn update_object_status(&self, id: &str, status: &str) -> AppResult<()> {
        self.conn.execute(
            "UPDATE world_objects SET status=?1 WHERE id=?2",
            params![status, id],
        )?;
        Ok(())
    }

    pub fn default_path(app_data: &Path) -> PathBuf {
        app_data.join("onlyvibe.db")
    }

    pub const SETTING_LAST_REPO_PATH: &'static str = "last_repository_path";
    pub const SETTING_LAST_SESSION_ID: &'static str = "last_session_id";
    pub const SETTING_OPENAI_API_KEY: &'static str = "openai_api_key";

    pub fn get_setting(&self, key: &str) -> AppResult<Option<String>> {
        self.conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()
            .map_err(AppError::from)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> AppResult<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn delete_setting(&self, key: &str) -> AppResult<()> {
        self.conn
            .execute("DELETE FROM settings WHERE key = ?1", params![key])?;
        Ok(())
    }

    pub fn remember_session(&self, repo_path: &str, session_id: &str) -> AppResult<()> {
        self.set_setting(Self::SETTING_LAST_REPO_PATH, repo_path)?;
        self.set_setting(Self::SETTING_LAST_SESSION_ID, session_id)?;
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenAiKeyStatus {
    pub configured: bool,
    /// Last four characters only; the raw key never leaves the backend.
    pub hint: Option<String>,
    /// `keychain` or `session` when configured.
    pub storage: Option<String>,
}

impl OpenAiKeyStatus {
    pub fn none() -> Self {
        Self {
            configured: false,
            hint: None,
            storage: None,
        }
    }

    pub fn for_key(key: &str, storage: &str) -> Self {
        let trimmed = key.trim();
        if trimmed.is_empty() {
            return Self::none();
        }
        let tail: String = {
            let chars: Vec<char> = trimmed.chars().collect();
            chars[chars.len().saturating_sub(4)..].iter().collect()
        };
        Self {
            configured: true,
            hint: Some(if trimmed.chars().count() <= 8 {
                "••••".to_string()
            } else {
                format!("••••{tail}")
            }),
            storage: Some(storage.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn setup() -> (tempfile::TempDir, Database) {
        let dir = tempdir().unwrap();
        let db = Database::open(&dir.path().join("test.db")).unwrap();
        let now = "2026-01-01T00:00:00Z".to_string();
        db.upsert_repository(&RepositoryRow {
            id: "repo1".into(),
            path: "/tmp/repo".into(),
            branch: "main".into(),
            created_at: now.clone(),
            updated_at: now.clone(),
        })
        .unwrap();
        db.create_walk(&WalkRow::new_coding(
            "walk1".into(),
            "repo1".into(),
            "tree".into(),
            "refs/heads/main".into(),
            "0".repeat(40),
            &now,
        ))
        .unwrap();
        (dir, db)
    }

    fn table_exists(db: &Database, table: &str) -> bool {
        db.conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
                params![table],
                |r| r.get::<_, i64>(0),
            )
            .unwrap()
            == 1
    }

    #[test]
    fn save_and_reload_progress() {
        let (_dir, db) = setup();
        db.save_walk_progress("walk1", 3.5, 0.0, -2.0, 12.5, "2026-01-01T00:01:00Z")
            .unwrap();
        let walk = db.get_walk("walk1").unwrap().unwrap();
        assert_eq!(walk.position_x, 3.5);
        assert_eq!(walk.position_z, -2.0);
        assert_eq!(walk.distance, 12.5);
        assert!(walk.consent_upload && walk.consent_apply && walk.consent_commit);
        assert_eq!(walk.pinned_ref.as_deref(), Some("refs/heads/main"));
    }

    #[test]
    fn migration_sets_user_version_and_is_reopenable() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("twice.db");
        {
            let db = Database::open(&path).unwrap();
            assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
        }
        let db = Database::open(&path).unwrap();
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
        for table in [
            "code_proposals",
            "code_applications",
            "code_commit_batches",
            "code_commit_members",
            "generation_jobs",
            "accepted_files",
        ] {
            assert!(table_exists(&db, table), "{table}");
        }
        // Tables that only text-collecting walks used are gone and are not recreated on reopen.
        for table in ["collections", "commits", "action_executions"] {
            assert!(!table_exists(&db, table), "{table}");
        }
    }

    #[test]
    fn migration_upgrades_old_database_and_refuses_its_non_coding_walks() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("old.db");
        {
            // A pre-coding install: only 001, no user_version.
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(include_str!("../../migrations/001_init.sql"))
                .unwrap();
            conn.execute(
                "INSERT INTO repositories (id, path, branch, authorized_commits, created_at, updated_at)
                 VALUES ('r', '/tmp/r', 'main', 1, 't', 't')",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO walks (id, repository_id, seed, score, distance, position_x, position_y, position_z, created_at, updated_at)
                 VALUES ('w', 'r', 'old seed', 42, 1.5, 0, 0, 0, 't', 't')",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO settings (key, value) VALUES ('last_session_id', 'w')",
                [],
            )
            .unwrap();
        }
        let db = Database::open(&path).unwrap();
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
        assert_eq!(
            db.get_setting("last_session_id").unwrap().as_deref(),
            Some("w")
        );
        assert!(dir.path().join("old.db.pre-coding.bak").exists());
        assert!(!table_exists(&db, "collections"));

        // The old row is preserved on disk but never loads as a walk.
        let err = db.get_walk("w").unwrap_err();
        assert!(matches!(err, AppError::UnsupportedWalk(_)), "{err}");
        assert!(db.list_walks_for_repo("r").unwrap().is_empty());
        let stored: (String, i64) = db
            .conn
            .query_row("SELECT mode, score FROM walks WHERE id='w'", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_ne!(stored.0, MODE_CODING);
        assert_eq!(stored.1, 42);
        drop(db);
        // Reopening does not rerun migrations (would fail on duplicate columns).
        Database::open(&path).unwrap();
    }

    #[test]
    fn new_walks_load_and_list_as_coding() {
        let (_dir, db) = setup();
        assert_eq!(db.list_walks_for_repo("repo1").unwrap().len(), 1);
        assert!(db.get_walk("missing").unwrap().is_none());
    }
}
