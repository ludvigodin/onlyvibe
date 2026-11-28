use crate::error::{AppError, AppResult};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub mod models;

pub use models::*;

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
        db.migrate()?;
        Ok(db)
    }

    fn migrate(&self) -> AppResult<()> {
        let sql = include_str!("../../migrations/001_init.sql");
        self.conn.execute_batch(sql)?;
        Ok(())
    }

    pub fn upsert_repository(&self, repo: &RepositoryRow) -> AppResult<()> {
        self.conn.execute(
            "INSERT INTO repositories (id, path, branch, authorized_commits, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(path) DO UPDATE SET
               branch=excluded.branch,
               authorized_commits=excluded.authorized_commits,
               updated_at=excluded.updated_at",
            params![
                repo.id,
                repo.path,
                repo.branch,
                repo.authorized_commits as i64,
                repo.created_at,
                repo.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn get_repository_by_path(&self, path: &str) -> AppResult<Option<RepositoryRow>> {
        self.conn
            .query_row(
                "SELECT id, path, branch, authorized_commits, created_at, updated_at
                 FROM repositories WHERE path = ?1",
                params![path],
                |row| {
                    Ok(RepositoryRow {
                        id: row.get(0)?,
                        path: row.get(1)?,
                        branch: row.get(2)?,
                        authorized_commits: row.get::<_, i64>(3)? != 0,
                        created_at: row.get(4)?,
                        updated_at: row.get(5)?,
                    })
                },
            )
            .optional()
            .map_err(AppError::from)
    }

    pub fn get_repository(&self, id: &str) -> AppResult<Option<RepositoryRow>> {
        self.conn
            .query_row(
                "SELECT id, path, branch, authorized_commits, created_at, updated_at
                 FROM repositories WHERE id = ?1",
                params![id],
                |row| {
                    Ok(RepositoryRow {
                        id: row.get(0)?,
                        path: row.get(1)?,
                        branch: row.get(2)?,
                        authorized_commits: row.get::<_, i64>(3)? != 0,
                        created_at: row.get(4)?,
                        updated_at: row.get(5)?,
                    })
                },
            )
            .optional()
            .map_err(AppError::from)
    }

    pub fn list_walks_for_repo(&self, repository_id: &str) -> AppResult<Vec<WalkRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, repository_id, seed, score, distance, position_x, position_y, position_z, created_at, updated_at
             FROM walks WHERE repository_id = ?1 ORDER BY updated_at DESC",
        )?;
        let rows = stmt.query_map(params![repository_id], |row| {
            Ok(WalkRow {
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
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn create_walk(&self, walk: &WalkRow) -> AppResult<()> {
        self.conn.execute(
            "INSERT INTO walks (id, repository_id, seed, score, distance, position_x, position_y, position_z, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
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
                walk.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn get_walk(&self, id: &str) -> AppResult<Option<WalkRow>> {
        self.conn
            .query_row(
                "SELECT id, repository_id, seed, score, distance, position_x, position_y, position_z, created_at, updated_at
                 FROM walks WHERE id = ?1",
                params![id],
                |row| {
                    Ok(WalkRow {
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
                    })
                },
            )
            .optional()
            .map_err(AppError::from)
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
            if (dx * dx + dz * dz).sqrt() <= radius {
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

    pub fn collect_object(
        &self,
        walk_id: &str,
        object_id: &str,
        collected_at: &str,
    ) -> AppResult<CollectResult> {
        let tx = self.conn.unchecked_transaction()?;
        let obj = tx
            .query_row(
                "SELECT id, text, points, collected, object_type FROM world_objects WHERE id=?1 AND walk_id=?2",
                params![object_id, walk_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, i64>(3)? != 0,
                        row.get::<_, String>(4)?,
                    ))
                },
            )
            .optional()?;

        let Some((id, text, points, collected, object_type)) = obj else {
            return Err(AppError::NotFound("object not found".into()));
        };
        if object_type == "action" {
            return Err(AppError::msg("actions are executed, not collected"));
        }
        if collected {
            let score: i64 = tx.query_row(
                "SELECT score FROM walks WHERE id=?1",
                params![walk_id],
                |r| r.get(0),
            )?;
            let pending: i64 = tx.query_row(
                "SELECT COUNT(*) FROM collections WHERE walk_id=?1 AND committed=0",
                params![walk_id],
                |r| r.get(0),
            )?;
            return Ok(CollectResult {
                already_collected: true,
                points_awarded: 0,
                score,
                pending_count: pending,
                text,
            });
        }

        tx.execute(
            "UPDATE world_objects SET collected=1 WHERE id=?1",
            params![id],
        )?;
        let collection_id = uuid::Uuid::new_v4().to_string();
        tx.execute(
            "INSERT INTO collections (id, walk_id, object_id, text, points, committed, batch_id, collected_at)
             VALUES (?1,?2,?3,?4,?5,0,NULL,?6)",
            params![collection_id, walk_id, id, text, points, collected_at],
        )?;
        tx.execute(
            "UPDATE walks SET score = score + ?1, updated_at=?2 WHERE id=?3",
            params![points, collected_at, walk_id],
        )?;
        let score: i64 = tx.query_row(
            "SELECT score FROM walks WHERE id=?1",
            params![walk_id],
            |r| r.get(0),
        )?;
        let pending: i64 = tx.query_row(
            "SELECT COUNT(*) FROM collections WHERE walk_id=?1 AND committed=0",
            params![walk_id],
            |r| r.get(0),
        )?;
        tx.commit()?;
        Ok(CollectResult {
            already_collected: false,
            points_awarded: points,
            score,
            pending_count: pending,
            text,
        })
    }

    pub fn pending_collections(&self, walk_id: &str) -> AppResult<Vec<CollectionRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, walk_id, object_id, text, points, committed, batch_id, collected_at
             FROM collections WHERE walk_id=?1 AND committed=0 ORDER BY collected_at ASC",
        )?;
        let rows = stmt.query_map(params![walk_id], |row| {
            Ok(CollectionRow {
                id: row.get(0)?,
                walk_id: row.get(1)?,
                object_id: row.get(2)?,
                text: row.get(3)?,
                points: row.get(4)?,
                committed: row.get::<_, i64>(5)? != 0,
                batch_id: row.get(6)?,
                collected_at: row.get(7)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn update_object_status(&self, id: &str, status: &str) -> AppResult<()> {
        self.conn.execute(
            "UPDATE world_objects SET status=?1 WHERE id=?2",
            params![status, id],
        )?;
        Ok(())
    }

    pub fn insert_action_execution(&self, exec: &ActionExecutionRow) -> AppResult<()> {
        self.conn.execute(
            "INSERT INTO action_executions (id, walk_id, action_id, batch_id, status, error_message, commit_hash, created_at, updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![
                exec.id,
                exec.walk_id,
                exec.action_id,
                exec.batch_id,
                exec.status,
                exec.error_message,
                exec.commit_hash,
                exec.created_at,
                exec.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn list_pending_executions(&self, walk_id: &str) -> AppResult<Vec<ActionExecutionRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, walk_id, action_id, batch_id, status, error_message, commit_hash, created_at, updated_at
             FROM action_executions WHERE walk_id=?1 AND status IN ('pending','running')",
        )?;
        let rows = stmt.query_map(params![walk_id], |row| {
            Ok(ActionExecutionRow {
                id: row.get(0)?,
                walk_id: row.get(1)?,
                action_id: row.get(2)?,
                batch_id: row.get(3)?,
                status: row.get(4)?,
                error_message: row.get(5)?,
                commit_hash: row.get(6)?,
                created_at: row.get(7)?,
                updated_at: row.get(8)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn complete_commit(
        &self,
        walk_id: &str,
        batch_id: &str,
        commit_hash: &str,
        points: i64,
        now: &str,
        action_id: &str,
    ) -> AppResult<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE collections SET committed=1, batch_id=?1 WHERE walk_id=?2 AND committed=0 AND (batch_id IS NULL OR batch_id=?1)",
            params![batch_id, walk_id],
        )?;
        tx.execute(
            "UPDATE walks SET score = score + ?1, updated_at=?2 WHERE id=?3",
            params![points, now, walk_id],
        )?;
        tx.execute(
            "INSERT INTO commits (id, walk_id, batch_id, commit_hash, points_awarded, created_at)
             VALUES (?1,?2,?3,?4,?5,?6)",
            params![
                uuid::Uuid::new_v4().to_string(),
                walk_id,
                batch_id,
                commit_hash,
                points,
                now
            ],
        )?;
        tx.execute(
            "UPDATE action_executions SET status='completed', commit_hash=?1, updated_at=?2 WHERE batch_id=?3",
            params![commit_hash, now, batch_id],
        )?;
        tx.execute(
            "UPDATE world_objects SET status='completed', collected=1 WHERE id=?1",
            params![action_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn fail_execution(&self, batch_id: &str, error: &str, now: &str) -> AppResult<()> {
        self.conn.execute(
            "UPDATE action_executions SET status='failed', error_message=?1, updated_at=?2 WHERE batch_id=?3",
            params![error, now, batch_id],
        )?;
        Ok(())
    }

    pub fn assign_batch_to_pending(&self, walk_id: &str, batch_id: &str) -> AppResult<Vec<String>> {
        let pending = self.pending_collections(walk_id)?;
        let ids: Vec<String> = pending.iter().map(|c| c.id.clone()).collect();
        for id in &ids {
            self.conn.execute(
                "UPDATE collections SET batch_id=?1 WHERE id=?2",
                params![batch_id, id],
            )?;
        }
        Ok(ids)
    }

    pub fn default_path(app_data: &Path) -> PathBuf {
        app_data.join("walkvibe.db")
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

    pub fn openai_key_status(&self) -> AppResult<OpenAiKeyStatus> {
        let key = self
            .get_setting(Self::SETTING_OPENAI_API_KEY)?
            .unwrap_or_default();
        let trimmed = key.trim();
        if trimmed.is_empty() {
            return Ok(OpenAiKeyStatus {
                configured: false,
                hint: None,
            });
        }
        let hint = if trimmed.len() <= 8 {
            "••••".to_string()
        } else {
            format!(
                "{}…{}",
                &trimmed[..4],
                &trimmed[trimmed.len().saturating_sub(4)..]
            )
        };
        Ok(OpenAiKeyStatus {
            configured: true,
            hint: Some(hint),
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectResult {
    pub already_collected: bool,
    pub points_awarded: i64,
    pub score: i64,
    pub pending_count: i64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenAiKeyStatus {
    pub configured: bool,
    pub hint: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::semantic::SemanticService;
    use crate::world;
    use tempfile::tempdir;

    fn setup() -> (tempfile::TempDir, Database) {
        let dir = tempdir().unwrap();
        let db = Database::open(&dir.path().join("test.db")).unwrap();
        let now = "2026-01-01T00:00:00Z".to_string();
        db.upsert_repository(&RepositoryRow {
            id: "repo1".into(),
            path: "/tmp/repo".into(),
            branch: "main".into(),
            authorized_commits: true,
            created_at: now.clone(),
            updated_at: now.clone(),
        })
        .unwrap();
        db.create_walk(&WalkRow {
            id: "walk1".into(),
            repository_id: "repo1".into(),
            seed: "tree".into(),
            score: 0,
            distance: 0.0,
            position_x: 0.0,
            position_y: 0.0,
            position_z: 0.0,
            created_at: now.clone(),
            updated_at: now,
        })
        .unwrap();
        (dir, db)
    }

    #[test]
    fn collect_is_idempotent() {
        let (_dir, db) = setup();
        let semantic = SemanticService::new();
        let objects =
            world::ensure_chunks_around(&db, &semantic, "walk1", "tree", 0.0, 0.0, true).unwrap();
        let word = objects
            .iter()
            .find(|o| o.object_type != "action")
            .expect("expected collectible");
        let first = db
            .collect_object("walk1", &word.id, "2026-01-01T00:00:01Z")
            .unwrap();
        assert!(!first.already_collected);
        assert_eq!(first.points_awarded, world::TEXT_REWARD);
        let second = db
            .collect_object("walk1", &word.id, "2026-01-01T00:00:02Z")
            .unwrap();
        assert!(second.already_collected);
        assert_eq!(second.points_awarded, 0);
        assert_eq!(second.score, first.score);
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
    }

    #[test]
    fn chunk_positions_are_stable() {
        let (_dir, db) = setup();
        let semantic = SemanticService::new();
        let a = world::ensure_chunks_around(&db, &semantic, "walk1", "tree", 0.0, 0.0, true)
            .unwrap();
        let b = world::ensure_chunks_around(&db, &semantic, "walk1", "tree", 0.0, 0.0, true)
            .unwrap();
        let map_a: std::collections::HashMap<_, _> =
            a.iter().map(|o| (o.id.clone(), o.position)).collect();
        for obj in &b {
            assert_eq!(map_a.get(&obj.id), Some(&obj.position));
        }
    }
}
