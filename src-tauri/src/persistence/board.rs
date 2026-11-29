//! Walk-scoped Hackbus-inspired agent board: messages, tasks, facts, path locks.

use super::*;
use std::collections::HashSet;

const TASK_LEASE_MS: i64 = 45 * 60 * 1000;
const LOCK_LEASE_MS: i64 = 30 * 60 * 1000;

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

impl Database {
    pub fn board_post(
        &self,
        walk_id: &str,
        agent: &str,
        channel: &str,
        text: &str,
    ) -> AppResult<i64> {
        self.conn.execute(
            "INSERT INTO board_msgs(walk_id, ts, agent, channel, text) VALUES(?1,?2,?3,?4,?5)",
            params![walk_id, now_ms(), agent, channel, text],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn board_feed(&self, walk_id: &str, limit: i64) -> AppResult<Vec<BoardMessage>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, walk_id, ts, agent, channel, text FROM board_msgs
             WHERE walk_id=?1 ORDER BY id DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![walk_id, limit], |r| {
            Ok(BoardMessage {
                id: r.get(0)?,
                walk_id: r.get(1)?,
                ts: r.get(2)?,
                agent: r.get(3)?,
                channel: r.get(4)?,
                text: r.get(5)?,
            })
        })?;
        let mut out: Vec<_> = rows.filter_map(|r| r.ok()).collect();
        out.reverse();
        Ok(out)
    }

    fn board_seen(&self, walk_id: &str, agent: &str) -> AppResult<()> {
        self.conn.execute(
            "INSERT INTO board_agents(walk_id, name, seen, cursor) VALUES(?1,?2,?3,0)
             ON CONFLICT(walk_id, name) DO UPDATE SET seen=excluded.seen",
            params![walk_id, agent, now_ms()],
        )?;
        Ok(())
    }

    pub fn board_inbox(
        &self,
        walk_id: &str,
        agent: &str,
        compact: bool,
    ) -> AppResult<Vec<String>> {
        self.board_seen(walk_id, agent)?;
        let cursor: i64 = self
            .conn
            .query_row(
                "SELECT cursor FROM board_agents WHERE walk_id=?1 AND name=?2",
                params![walk_id, agent],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let limit = if compact { 4i64 } else { 30 };
        let mut stmt = self.conn.prepare(
            "SELECT id, agent, channel, text FROM board_msgs
             WHERE walk_id=?1 AND id>?2 AND agent!=?3 ORDER BY id LIMIT ?4",
        )?;
        let rows: Vec<(i64, String, String, String)> = stmt
            .query_map(params![walk_id, cursor, agent, limit], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .filter_map(|r| r.ok())
            .collect();
        if let Some((last, _, _, _)) = rows.last() {
            self.conn.execute(
                "UPDATE board_agents SET cursor=?1 WHERE walk_id=?2 AND name=?3",
                params![last, walk_id, agent],
            )?;
        }
        Ok(rows
            .into_iter()
            .map(|(id, a, ch, text)| {
                if compact {
                    format!("#{id} {a} #{ch}: {text}")
                } else {
                    format!("[{a} #{ch}] {text}")
                }
            })
            .collect())
    }

    pub fn board_set_fact(
        &self,
        walk_id: &str,
        key: &str,
        value: &str,
        agent: &str,
    ) -> AppResult<()> {
        self.conn.execute(
            "INSERT INTO board_facts(walk_id, key, value, agent, ts) VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(walk_id, key) DO UPDATE SET value=excluded.value, agent=excluded.agent, ts=excluded.ts",
            params![walk_id, key, value, agent, now_ms()],
        )?;
        Ok(())
    }

    pub fn board_get_fact(&self, walk_id: &str, key: &str) -> AppResult<Option<String>> {
        self.conn
            .query_row(
                "SELECT value FROM board_facts WHERE walk_id=?1 AND key=?2",
                params![walk_id, key],
                |r| r.get(0),
            )
            .optional()
            .map_err(AppError::from)
    }

    pub fn board_clear_fact(&self, walk_id: &str, key: &str) -> AppResult<()> {
        self.conn.execute(
            "DELETE FROM board_facts WHERE walk_id=?1 AND key=?2",
            params![walk_id, key],
        )?;
        Ok(())
    }

    pub fn board_task_for_proposal(&self, proposal_id: &str) -> AppResult<Option<BoardTask>> {
        self.conn
            .query_row(
                "SELECT id, walk_id, proposal_id, title, status, owner, lease, ts
                 FROM board_tasks WHERE proposal_id=?1",
                params![proposal_id],
                |r| {
                    Ok(BoardTask {
                        id: r.get(0)?,
                        walk_id: r.get(1)?,
                        proposal_id: r.get(2)?,
                        title: r.get(3)?,
                        status: r.get(4)?,
                        owner: r.get(5)?,
                        lease: r.get(6)?,
                        ts: r.get(7)?,
                    })
                },
            )
            .optional()
            .map_err(AppError::from)
    }

    pub fn board_insert_task(
        &self,
        walk_id: &str,
        proposal_id: &str,
        title: &str,
    ) -> AppResult<i64> {
        self.conn.execute(
            "INSERT INTO board_tasks(walk_id, proposal_id, title, status, ts) VALUES(?1,?2,?3,'open',?4)",
            params![walk_id, proposal_id, title, now_ms()],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn board_active_councils(&self, walk_id: &str) -> AppResult<i64> {
        let n = now_ms();
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM board_tasks
             WHERE walk_id=?1 AND status IN ('claimed','discussing','implementing')
               AND (lease IS NULL OR lease > ?2)",
            params![walk_id, n],
            |r| r.get(0),
        )?)
    }

    /// Titles + statuses of queued + in-flight council tasks (HUD / capacity copy).
    pub fn board_active_task_summaries(&self, walk_id: &str) -> AppResult<Vec<(String, String)>> {
        let n = now_ms();
        let mut stmt = self.conn.prepare(
            "SELECT COALESCE(t.title, p.title), t.status
             FROM board_tasks t
             LEFT JOIN code_proposals p ON p.id = t.proposal_id
             WHERE t.walk_id=?1
               AND t.status IN ('queued','claimed','discussing','implementing')
               AND (t.lease IS NULL OR t.lease > ?2 OR t.status='queued')
             ORDER BY t.id ASC",
        )?;
        let rows = stmt.query_map(params![walk_id, n], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// Player collect: move a ready/open task onto the agent queue.
    pub fn board_enqueue_collect(&self, walk_id: &str, proposal_id: &str) -> AppResult<()> {
        let now = crate::state::now_rfc3339();
        let tx = self.conn.unchecked_transaction()?;
        let status: String = tx.query_row(
            "SELECT status FROM code_proposals WHERE id=?1 AND walk_id=?2",
            params![proposal_id, walk_id],
            |r| r.get(0),
        )?;
        if status != "ready" {
            return Err(AppError::msg(format!("proposal is {status}, not ready")));
        }
        let updated = tx.execute(
            "UPDATE board_tasks SET status='queued', owner=NULL, lease=NULL
             WHERE proposal_id=?1 AND walk_id=?2 AND status IN ('open','queued')",
            params![proposal_id, walk_id],
        )?;
        if updated == 0 {
            return Err(AppError::msg("no open board task for proposal"));
        }
        tx.execute(
            "UPDATE code_proposals SET status='queued', updated_at=?1 WHERE id=?2 AND status='ready'",
            params![now, proposal_id],
        )?;
        tx.execute(
            "UPDATE world_objects SET status='queued'
             WHERE id=(SELECT object_id FROM code_proposals WHERE id=?1)",
            params![proposal_id],
        )?;
        tx.commit()?;
        let _ = self.board_post(
            walk_id,
            "system",
            "queue",
            &format!("Queued for agents: {proposal_id}"),
        );
        Ok(())
    }

    /// Claim the oldest queued task when under the concurrent council cap.
    pub fn board_claim_next_queued(
        &self,
        walk_id: &str,
        owner: &str,
        max_councils: i64,
    ) -> AppResult<Option<BoardTask>> {
        let tx = self.conn.unchecked_transaction()?;
        let n = now_ms();
        // Expired in-flight → back on the queue (player already collected them).
        tx.execute(
            "UPDATE board_tasks SET status='queued', owner=NULL, lease=NULL
             WHERE walk_id=?1 AND status IN ('claimed','discussing','implementing')
               AND lease IS NOT NULL AND lease < ?2",
            params![walk_id, n],
        )?;
        tx.execute(
            "UPDATE code_proposals SET status='queued', updated_at=?1
             WHERE walk_id=?2 AND id IN (
               SELECT proposal_id FROM board_tasks WHERE walk_id=?2 AND status='queued'
             ) AND status IN ('discussing','implementing','claimed')",
            params![crate::state::now_rfc3339(), walk_id],
        )?;
        let active: i64 = tx.query_row(
            "SELECT COUNT(*) FROM board_tasks
             WHERE walk_id=?1 AND status IN ('claimed','discussing','implementing')
               AND (lease IS NULL OR lease > ?2)",
            params![walk_id, n],
            |r| r.get(0),
        )?;
        if active >= max_councils {
            return Ok(None);
        }
        let next: Option<(i64, String)> = tx
            .query_row(
                "SELECT id, proposal_id FROM board_tasks
                 WHERE walk_id=?1 AND status='queued' ORDER BY id ASC LIMIT 1",
                params![walk_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((task_id, proposal_id)) = next else {
            return Ok(None);
        };
        tx.execute(
            "UPDATE board_tasks SET status='discussing', owner=?1, lease=?2 WHERE id=?3",
            params![owner, n + TASK_LEASE_MS, task_id],
        )?;
        tx.execute(
            "UPDATE code_proposals SET status='discussing', updated_at=?1 WHERE id=?2",
            params![crate::state::now_rfc3339(), proposal_id],
        )?;
        tx.execute(
            "UPDATE world_objects SET status='discussing'
             WHERE id=(SELECT object_id FROM code_proposals WHERE id=?1)",
            params![proposal_id],
        )?;
        tx.commit()?;
        self.board_task_for_proposal(&proposal_id)
    }

    /// Claim an open task for a council. Returns None if already claimed or at capacity.
    pub fn board_claim_task(
        &self,
        walk_id: &str,
        proposal_id: &str,
        owner: &str,
        max_councils: i64,
    ) -> AppResult<Option<BoardTask>> {
        let tx = self.conn.unchecked_transaction()?;
        let n = now_ms();
        // Expire stale claims back to queued if the player already took them, else open.
        tx.execute(
            "UPDATE board_tasks SET status='open', owner=NULL, lease=NULL
             WHERE walk_id=?1 AND status IN ('claimed','discussing','implementing') AND lease IS NOT NULL AND lease < ?2",
            params![walk_id, n],
        )?;
        let active: i64 = tx.query_row(
            "SELECT COUNT(*) FROM board_tasks
             WHERE walk_id=?1 AND status IN ('claimed','discussing','implementing')
               AND (lease IS NULL OR lease > ?2)",
            params![walk_id, n],
            |r| r.get(0),
        )?;
        if active >= max_councils {
            return Ok(None);
        }
        let updated = tx.execute(
            "UPDATE board_tasks SET status='discussing', owner=?1, lease=?2
             WHERE proposal_id=?3 AND walk_id=?4 AND status IN ('open','queued')",
            params![owner, n + TASK_LEASE_MS, proposal_id, walk_id],
        )?;
        if updated == 0 {
            return Ok(None);
        }
        tx.execute(
            "UPDATE code_proposals SET status='discussing', updated_at=?1
             WHERE id=?2 AND status IN ('ready','queued')",
            params![crate::state::now_rfc3339(), proposal_id],
        )?;
        tx.execute(
            "UPDATE world_objects SET status='discussing'
             WHERE id=(SELECT object_id FROM code_proposals WHERE id=?1)",
            params![proposal_id],
        )?;
        tx.commit()?;
        self.board_task_for_proposal(proposal_id)
    }

    pub fn board_set_task_status(&self, task_id: i64, status: &str) -> AppResult<()> {
        self.conn.execute(
            "UPDATE board_tasks SET status=?1, lease=?2 WHERE id=?3",
            params![status, now_ms() + TASK_LEASE_MS, task_id],
        )?;
        Ok(())
    }

    pub fn board_expire_stale_tasks(&self, walk_id: &str) -> AppResult<Vec<String>> {
        let n = now_ms();
        let mut stmt = self.conn.prepare(
            "SELECT proposal_id FROM board_tasks
             WHERE walk_id=?1 AND status IN ('discussing','implementing','claimed')
               AND lease IS NOT NULL AND lease < ?2",
        )?;
        let rows = stmt.query_map(params![walk_id, n], |r| r.get(0))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn board_fail_task(&self, proposal_id: &str, reason: &str) -> AppResult<()> {
        let walk_id: String = self.conn.query_row(
            "SELECT walk_id FROM code_proposals WHERE id=?1",
            params![proposal_id],
            |r| r.get(0),
        )?;
        let now = crate::state::now_rfc3339();
        let tx = self.conn.unchecked_transaction()?;
        let task_id: Option<i64> = tx
            .query_row(
                "SELECT id FROM board_tasks WHERE proposal_id=?1",
                params![proposal_id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(tid) = task_id {
            tx.execute(
                "DELETE FROM board_locks WHERE task_id=?1",
                params![tid],
            )?;
            tx.execute(
                "UPDATE board_tasks SET status='failed', owner=NULL, lease=NULL WHERE id=?1",
                params![tid],
            )?;
        }
        tx.execute(
            "UPDATE code_proposals SET status='failed', updated_at=?1 WHERE id=?2",
            params![now, proposal_id],
        )?;
        tx.execute(
            "UPDATE world_objects SET status='failed'
             WHERE id=(SELECT object_id FROM code_proposals WHERE id=?1)",
            params![proposal_id],
        )?;
        tx.commit()?;
        self.board_set_fact(&walk_id, &format!("fail:{proposal_id}"), reason, "system")?;
        Ok(())
    }

    /// Reset a failed recommendation so the player can collect it again.
    pub fn board_reset_failed_proposal(&self, proposal_id: &str) -> AppResult<()> {
        let now = crate::state::now_rfc3339();
        let walk_id: String = self.conn.query_row(
            "SELECT walk_id FROM code_proposals WHERE id=?1",
            params![proposal_id],
            |r| r.get(0),
        )?;
        let status: String = self.conn.query_row(
            "SELECT status FROM code_proposals WHERE id=?1",
            params![proposal_id],
            |r| r.get(0),
        )?;
        if status != "failed" {
            return Err(AppError::msg("proposal is not failed"));
        }
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE board_tasks SET status='open', owner=NULL, lease=NULL WHERE proposal_id=?1",
            params![proposal_id],
        )?;
        tx.execute(
            "UPDATE code_proposals SET status='ready', updated_at=?1 WHERE id=?2",
            params![now, proposal_id],
        )?;
        tx.execute(
            "UPDATE world_objects SET status='ready'
             WHERE id=(SELECT object_id FROM code_proposals WHERE id=?1)",
            params![proposal_id],
        )?;
        tx.execute(
            "DELETE FROM board_facts WHERE walk_id=?1 AND key=?2",
            params![walk_id, format!("fail:{proposal_id}")],
        )?;
        tx.execute(
            "DELETE FROM board_facts WHERE walk_id=?1 AND key=?2",
            params![walk_id, format!("verify_fail:{proposal_id}")],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Normalize and validate a repository-relative lock path (Hackbus rules).
    pub fn normalize_lock_path(value: &str) -> AppResult<String> {
        let path = value.trim().trim_end_matches('/').replace('\\', "/");
        let path = {
            let mut parts = Vec::new();
            for p in path.split('/') {
                if p.is_empty() || p == "." {
                    continue;
                }
                if p == ".." {
                    return Err(AppError::msg("lock paths must be relative to the repository"));
                }
                parts.push(p);
            }
            if parts.is_empty() {
                ".".to_string()
            } else {
                parts.join("/")
            }
        };
        if path.starts_with('/') {
            return Err(AppError::msg("lock paths must be relative to the repository"));
        }
        Ok(path)
    }

    fn lock_overlap(a: &str, b: &str) -> bool {
        a == "."
            || b == "."
            || a == b
            || a.starts_with(&(b.trim_end_matches('/').to_string() + "/"))
            || b.starts_with(&(a.trim_end_matches('/').to_string() + "/"))
    }

    pub fn board_active_lock_paths(&self, walk_id: &str) -> AppResult<HashSet<String>> {
        let n = now_ms();
        self.conn
            .execute(
                "DELETE FROM board_locks WHERE walk_id=?1 AND until < ?2",
                params![walk_id, n],
            )?;
        let mut stmt = self
            .conn
            .prepare("SELECT path FROM board_locks WHERE walk_id=?1")?;
        let rows = stmt.query_map(params![walk_id], |r| r.get::<_, String>(0))?;
        let mut out = HashSet::new();
        for r in rows {
            out.insert(r?);
        }
        Ok(out)
    }

    /// Grant all-or-nothing locks for `paths` to `task_id`. Returns Err on conflict.
    pub fn board_lock_paths(
        &self,
        walk_id: &str,
        task_id: i64,
        paths: &[String],
    ) -> AppResult<()> {
        let n = now_ms();
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM board_locks WHERE walk_id=?1 AND until < ?2",
            params![walk_id, n],
        )?;
        let mut existing: Vec<(String, i64)> = {
            let mut stmt = tx.prepare("SELECT path, task_id FROM board_locks WHERE walk_id=?1")?;
            let rows = stmt.query_map(params![walk_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.filter_map(|r| r.ok()).collect()
        };
        // Drop this task's prior locks.
        tx.execute(
            "DELETE FROM board_locks WHERE walk_id=?1 AND task_id=?2",
            params![walk_id, task_id],
        )?;
        existing.retain(|(_, tid)| *tid != task_id);

        let mut normalized = Vec::new();
        for p in paths {
            normalized.push(Self::normalize_lock_path(p)?);
        }
        for path in &normalized {
            for (other, _) in &existing {
                if Self::lock_overlap(path, other) {
                    return Err(AppError::msg(format!(
                        "path lock conflict: {path} overlaps {other}"
                    )));
                }
            }
        }
        let until = n + LOCK_LEASE_MS;
        for path in &normalized {
            tx.execute(
                "INSERT INTO board_locks(walk_id, path, task_id, until) VALUES(?1,?2,?3,?4)",
                params![walk_id, path, task_id, until],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn board_release_locks(&self, task_id: i64) -> AppResult<()> {
        self.conn
            .execute("DELETE FROM board_locks WHERE task_id=?1", params![task_id])?;
        Ok(())
    }

    pub fn board_brief(&self, walk_id: &str, agent: &str, seed: &str) -> AppResult<String> {
        self.board_seen(walk_id, agent)?;
        let facts: Vec<(String, String)> = {
            let mut stmt = self
                .conn
                .prepare("SELECT key, value FROM board_facts WHERE walk_id=?1 ORDER BY key")?;
            let rows = stmt.query_map(params![walk_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.filter_map(|r| r.ok()).collect()
        };
        let tasks: Vec<String> = {
            let mut stmt = self.conn.prepare(
                "SELECT id, status, title FROM board_tasks WHERE walk_id=?1 AND status!='done' ORDER BY id",
            )?;
            let rows = stmt.query_map(params![walk_id], |r| {
                Ok(format!(
                    "#{} [{}] {}",
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?
                ))
            })?;
            rows.filter_map(|r| r.ok()).collect()
        };
        let recent = self.board_feed(walk_id, 12)?;
        let mut lines = vec![
            format!("# onlyvibe brief for {agent}"),
            format!("## seed\n{seed}"),
            "## open tasks".into(),
        ];
        if tasks.is_empty() {
            lines.push("(none)".into());
        } else {
            lines.extend(tasks);
        }
        if !facts.is_empty() {
            lines.push("## facts".into());
            for (k, v) in facts {
                lines.push(format!("- {k}: {v}"));
            }
        }
        lines.push("## recent".into());
        for m in recent {
            lines.push(format!("{} #{}: {}", m.agent, m.channel, m.text));
        }
        Ok(lines.join("\n"))
    }
}
