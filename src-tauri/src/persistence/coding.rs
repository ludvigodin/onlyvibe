//! Coding-mode persistence: proposals, application journal, commit batches, generation jobs.
//!
//! Every multi-row transition here runs in one SQLite transaction with state predicates so it is
//! safe to repeat (idempotent) and awards points at most once.

use super::*;
use crate::coding::council::AgreedPlan;
use std::collections::{BTreeMap, HashMap, HashSet};

fn format_proposal_path_label(paths: &[String]) -> String {
    let paths: Vec<_> = paths
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .map(|p| p.to_string())
        .collect();
    if paths.is_empty() {
        return String::new();
    }
    if paths.len() == 1 {
        return paths[0].clone();
    }
    if paths.len() <= 3 {
        return paths.join(", ");
    }
    format!("{}, +{} more", paths[0], paths.len() - 1)
}

fn line_count_bytes(bytes: &[u8]) -> i64 {
    if bytes.is_empty() {
        return 0;
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.lines().count() as i64,
        Err(_) => bytes.iter().filter(|&&b| b == b'\n').count() as i64 + 1,
    }
}

const PROPOSAL_COLUMNS: &str = "id, object_id, walk_id, base_revision, base_head, title, summary, \
     why, likely_paths_json, effort, model, context_digest, status, created_at, updated_at";

fn parse_likely_paths_json(raw: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(raw).unwrap_or_default()
}

fn proposal_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<CodeProposalRow> {
    let likely_paths_json: String = row.get(8)?;
    Ok(CodeProposalRow {
        id: row.get(0)?,
        object_id: row.get(1)?,
        walk_id: row.get(2)?,
        base_revision: row.get(3)?,
        base_head: row.get(4)?,
        title: row.get(5)?,
        summary: row.get(6)?,
        why: row.get(7)?,
        likely_paths: parse_likely_paths_json(&likely_paths_json),
        effort: row.get(9)?,
        model: row.get(10)?,
        context_digest: row.get(11)?,
        status: row.get(12)?,
        created_at: row.get(13)?,
        updated_at: row.get(14)?,
    })
}

const APPLICATION_COLUMNS: &str = "id, proposal_id, walk_id, object_id, target_path, before_bytes, after_bytes, before_hash, after_hash, \
     base_revision, state, points, batch_id, created_at, updated_at";

fn application_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<CodeApplicationRow> {
    Ok(CodeApplicationRow {
        id: row.get(0)?,
        proposal_id: row.get(1)?,
        walk_id: row.get(2)?,
        object_id: row.get(3)?,
        target_path: row.get(4)?,
        before_bytes: row.get(5)?,
        after_bytes: row.get(6)?,
        before_hash: row.get(7)?,
        after_hash: row.get(8)?,
        base_revision: row.get(9)?,
        state: row.get(10)?,
        points: row.get(11)?,
        batch_id: row.get(12)?,
        created_at: row.get(13)?,
        updated_at: row.get(14)?,
    })
}

const BATCH_COLUMNS: &str = "id, walk_id, repository_id, expected_parent, expected_ref, expected_paths_json, expected_hashes_json, \
     state, commit_hash, error_message, points_awarded, action_id, created_at, updated_at";

fn batch_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<CodeCommitBatchRow> {
    let paths_json: String = row.get(5)?;
    let hashes_json: String = row.get(6)?;
    let bad = |e: serde_json::Error| {
        rusqlite::Error::FromSqlConversionFailure(5, rusqlite::types::Type::Text, Box::new(e))
    };
    Ok(CodeCommitBatchRow {
        id: row.get(0)?,
        walk_id: row.get(1)?,
        repository_id: row.get(2)?,
        expected_parent: row.get(3)?,
        expected_ref: row.get(4)?,
        expected_paths: serde_json::from_str(&paths_json).map_err(bad)?,
        expected_hashes: serde_json::from_str(&hashes_json).map_err(bad)?,
        state: row.get(7)?,
        commit_hash: row.get(8)?,
        error_message: row.get(9)?,
        points_awarded: row.get(10)?,
        action_id: row.get(11)?,
        created_at: row.get(12)?,
        updated_at: row.get(13)?,
    })
}

fn tx_score_and_pending(
    tx: &rusqlite::Transaction<'_>,
    walk_id: &str,
) -> AppResult<(i64, i64, i64)> {
    let (score, revision): (i64, i64) = tx.query_row(
        "SELECT score, COALESCE(workspace_revision, 0) FROM walks WHERE id=?1",
        params![walk_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let pending: i64 = tx.query_row(
        "SELECT COUNT(*) FROM code_applications WHERE walk_id=?1 AND state='applied'",
        params![walk_id],
        |r| r.get(0),
    )?;
    Ok((score, pending, revision))
}

/// Mark every still-ready proposal for the walk stale (the project changed outside OnlyVibe).
fn stale_ready_proposals(
    tx: &rusqlite::Transaction<'_>,
    walk_id: &str,
    now: &str,
) -> AppResult<()> {
    tx.execute(
        "UPDATE world_objects SET status='stale'
         WHERE id IN (SELECT object_id FROM code_proposals WHERE walk_id=?1 AND status='ready')",
        params![walk_id],
    )?;
    tx.execute(
        "UPDATE code_proposals SET status='stale', updated_at=?2 WHERE walk_id=?1 AND status='ready'",
        params![walk_id, now],
    )?;
    Ok(())
}

/// OnlyVibe's own build keeps the other ideas on the map: they stay collectable, and the council
/// plans each one against the current files anyway.
fn keep_ready_proposals(tx: &rusqlite::Transaction<'_>, walk_id: &str) -> AppResult<()> {
    tx.execute(
        "UPDATE code_proposals
         SET base_revision=(SELECT COALESCE(workspace_revision, 0) FROM walks WHERE id=?1)
         WHERE walk_id=?1 AND status='ready'",
        params![walk_id],
    )?;
    Ok(())
}

/// `Title — summary` for the recommender's walk memory.
fn memory_line(title: &str, summary: &str) -> Option<String> {
    let title = title.trim();
    if title.is_empty() {
        return None;
    }
    let summary: String = summary
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(120)
        .collect();
    Some(if summary.is_empty() {
        title.to_string()
    } else {
        format!("{title} — {summary}")
    })
}

impl Database {
    // ---------------------------------------------------------------- walk coding flags

    pub fn set_generation_status(&self, walk_id: &str, status: Option<&str>) -> AppResult<()> {
        self.conn.execute(
            "UPDATE walks SET generation_status=?1 WHERE id=?2",
            params![status, walk_id],
        )?;
        Ok(())
    }

    pub fn set_recovery_status(&self, walk_id: &str, status: Option<&str>) -> AppResult<()> {
        self.conn.execute(
            "UPDATE walks SET recovery_status=?1 WHERE id=?2",
            params![status, walk_id],
        )?;
        Ok(())
    }

    /// Soft-continue after an outside HEAD move: pin the new head, bump revision, stale ready
    /// proposals, clear a clean-tree ledger (applied apps / abandoned frozen batches), and clear
    /// recovery/generation status. Caller must have verified the checkout is clean on the pinned
    /// branch with no ambiguous journals.
    pub fn repin_walk_head(&self, walk_id: &str, new_head: &str, now: &str) -> AppResult<i64> {
        let tx = self.conn.unchecked_transaction()?;
        // Tree matches the new HEAD: drop OnlyVibe's pending ledger without awarding a commit.
        let open: Vec<(String, String)> = {
            let mut stmt = tx.prepare(
                "SELECT id, state FROM code_commit_batches
                 WHERE walk_id=?1 AND state IN ('frozen','committing','blocked')",
            )?;
            let rows = stmt.query_map(params![walk_id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row?);
            }
            out
        };
        for (id, state) in &open {
            if state == "committing" {
                return Err(AppError::UnsafeGitState(
                    "a OnlyVibe commit is still in progress; wait or recover before continuing"
                        .into(),
                ));
            }
            tx.execute(
                "UPDATE code_commit_batches SET state='abandoned', error_message=?2, updated_at=?3
                 WHERE id=?1 AND state != 'committed'",
                params![
                    id,
                    "HEAD moved outside OnlyVibe while the tree was clean",
                    now
                ],
            )?;
        }
        tx.execute(
            "UPDATE code_applications SET state='resolved', updated_at=?2
             WHERE walk_id=?1 AND state='applied'",
            params![walk_id, now],
        )?;
        tx.execute(
            "UPDATE walks SET expected_head=?1,
                    workspace_revision = COALESCE(workspace_revision, 0) + 1,
                    recovery_status=NULL, generation_status=NULL, updated_at=?2
             WHERE id=?3",
            params![new_head, now, walk_id],
        )?;
        stale_ready_proposals(&tx, walk_id, now)?;
        let revision: i64 = tx.query_row(
            "SELECT COALESCE(workspace_revision, 0) FROM walks WHERE id=?1",
            params![walk_id],
            |r| r.get(0),
        )?;
        tx.commit()?;
        Ok(revision)
    }

    pub fn set_coding_paused(&self, walk_id: &str, paused: bool) -> AppResult<()> {
        self.conn.execute(
            "UPDATE walks SET coding_paused=?1 WHERE id=?2",
            params![paused as i64, walk_id],
        )?;
        Ok(())
    }

    // ---------------------------------------------------------------- pending counts

    /// Applied-but-uncommitted source changes (frozen-in-batch members included).
    pub fn pending_coding_applications(&self, walk_id: &str) -> AppResult<i64> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM code_applications WHERE walk_id=?1 AND state='applied'",
            params![walk_id],
            |r| r.get(0),
        )?)
    }

    /// True when any coding walk on this repository has unresolved source changes or journals.
    pub fn repo_has_unfinished_coding_work(&self, repository_id: &str) -> AppResult<bool> {
        let apps: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM code_applications a JOIN walks w ON w.id = a.walk_id
             WHERE w.repository_id=?1 AND a.state IN ('prepared','applied','blocked')",
            params![repository_id],
            |r| r.get(0),
        )?;
        let batches: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM code_commit_batches
             WHERE repository_id=?1 AND state IN ('frozen','committing','blocked')",
            params![repository_id],
            |r| r.get(0),
        )?;
        Ok(apps + batches > 0)
    }

    // ---------------------------------------------------------------- proposals

    pub fn get_proposal(&self, id: &str) -> AppResult<Option<CodeProposalRow>> {
        let sql = format!("SELECT {PROPOSAL_COLUMNS} FROM code_proposals WHERE id=?1");
        self.conn
            .query_row(&sql, params![id], proposal_from_row)
            .optional()
            .map_err(AppError::from)
    }

    /// Look up by world object id, falling back to proposal id.
    pub fn get_proposal_by_object(&self, object_id: &str) -> AppResult<Option<CodeProposalRow>> {
        let sql = format!(
            "SELECT {PROPOSAL_COLUMNS} FROM code_proposals WHERE object_id=?1 OR id=?1 LIMIT 1"
        );
        self.conn
            .query_row(&sql, params![object_id], proposal_from_row)
            .optional()
            .map_err(AppError::from)
    }

    pub fn ready_proposal_count_near(
        &self,
        walk_id: &str,
        revision: i64,
        x: f64,
        z: f64,
        radius: f64,
    ) -> AppResult<i64> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM code_proposals p
             JOIN world_objects o ON o.id=p.object_id
             WHERE p.walk_id=?1 AND p.status='ready' AND p.base_revision=?2 AND o.collected=0
               AND (o.position_x-?3)*(o.position_x-?3)+(o.position_z-?4)*(o.position_z-?4)<=?5",
            params![walk_id, revision, x, z, radius * radius],
            |r| r.get(0),
        )?)
    }

    pub fn ready_proposal_titles(&self, walk_id: &str) -> AppResult<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT title FROM code_proposals WHERE walk_id=?1 AND status='ready' ORDER BY created_at",
        )?;
        let rows = stmt.query_map(params![walk_id], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Every idea the player can see or has collected, with its place on the map.
    pub fn ideas_on_map(&self, walk_id: &str) -> AppResult<Vec<PlacedIdea>> {
        let mut stmt = self.conn.prepare(
            "SELECT p.title, p.summary, p.status, o.position_x, o.position_z
             FROM code_proposals p
             JOIN world_objects o ON o.id = p.object_id
             WHERE p.walk_id=?1
               AND p.status IN ('ready','queued','discussing','implementing','applied','done')
             ORDER BY p.created_at, p.id",
        )?;
        let rows = stmt.query_map(params![walk_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, f64>(3)?,
                r.get::<_, f64>(4)?,
            ))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (title, summary, status, x, z) = r?;
            let state = match status.as_str() {
                "ready" => "on the map",
                "applied" | "done" => "built",
                _ => "collected",
            };
            out.extend(memory_line(&title, &summary).map(|line| PlacedIdea { line, state, x, z }));
        }
        Ok(out)
    }

    /// Cull ready, uncollected proposals outside `radius` of `(x, z)` (deep fog). Returns how many
    /// were marked stale. Never touches in-flight council work.
    pub fn cull_far_ready_proposals(
        &self,
        walk_id: &str,
        x: f64,
        z: f64,
        radius: f64,
        now: &str,
    ) -> AppResult<usize> {
        let mut stmt = self.conn.prepare(
            "SELECT p.id, o.position_x, o.position_z
             FROM code_proposals p
             JOIN world_objects o ON o.id = p.object_id
             WHERE p.walk_id=?1 AND p.status='ready' AND o.collected=0",
        )?;
        let rows = stmt.query_map(params![walk_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, f64>(1)?,
                r.get::<_, f64>(2)?,
            ))
        })?;
        let mut far: Vec<String> = Vec::new();
        for r in rows {
            let (id, px, pz) = r?;
            let d = ((px - x).powi(2) + (pz - z).powi(2)).sqrt();
            if d > radius {
                far.push(id);
            }
        }
        let n = far.len();
        for id in &far {
            self.mark_proposal(id, "stale", now)?;
        }
        Ok(n)
    }

    /// Seconds since the most recent generation job update for this walk+revision (any state).
    pub fn seconds_since_last_generation_activity(
        &self,
        walk_id: &str,
        revision: i64,
        now: &str,
    ) -> AppResult<Option<i64>> {
        let updated: Option<String> = self
            .conn
            .query_row(
                "SELECT updated_at FROM generation_jobs
                 WHERE walk_id=?1 AND workspace_revision=?2
                 ORDER BY updated_at DESC LIMIT 1",
                params![walk_id, revision],
                |r| r.get(0),
            )
            .optional()?;
        let Some(updated) = updated else {
            return Ok(None);
        };
        let now_dt =
            chrono::DateTime::parse_from_rfc3339(now).map_err(|e| AppError::msg(e.to_string()))?;
        let then = chrono::DateTime::parse_from_rfc3339(&updated)
            .map_err(|e| AppError::msg(e.to_string()))?;
        Ok(Some((now_dt - then).num_seconds()))
    }

    /// Distinct target paths recorded for a proposal (application journal), oldest first.
    pub fn proposal_application_paths(&self, proposal_id: &str) -> AppResult<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT target_path FROM code_applications
             WHERE proposal_id=?1 ORDER BY target_path ASC",
        )?;
        let rows = stmt.query_map(params![proposal_id], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Paths from an agreed council plan fact, when present.
    pub fn proposal_paths_from_plan(
        &self,
        walk_id: &str,
        proposal_id: &str,
    ) -> AppResult<Vec<String>> {
        let key = format!("plan:{proposal_id}");
        let Some(raw) = self.board_get_fact(walk_id, &key)? else {
            return Ok(Vec::new());
        };
        let Ok(plan) = serde_json::from_str::<AgreedPlan>(&raw) else {
            return Ok(Vec::new());
        };
        Ok(plan.paths)
    }

    /// Human-readable path label for previews and world metadata.
    /// Prefer journaled apply paths, then agreed plan, then recommender `likely_paths`.
    pub fn resolve_proposal_path(&self, walk_id: &str, proposal_id: &str) -> AppResult<String> {
        let from_apps = self.proposal_application_paths(proposal_id)?;
        let paths = if !from_apps.is_empty() {
            from_apps
        } else {
            let from_plan = self.proposal_paths_from_plan(walk_id, proposal_id)?;
            if !from_plan.is_empty() {
                from_plan
            } else if let Some(p) = self.get_proposal(proposal_id)? {
                p.likely_paths
            } else {
                Vec::new()
            }
        };
        Ok(format_proposal_path_label(&paths))
    }

    /// Aggregate line delta from application journal rows (when bytes are stored).
    pub fn proposal_line_delta(&self, proposal_id: &str) -> AppResult<(i64, i64)> {
        let sql = "SELECT before_bytes, after_bytes FROM code_applications WHERE proposal_id=?1";
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(params![proposal_id], |r| {
            Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Vec<u8>>(1)?))
        })?;
        let mut added = 0i64;
        let mut removed = 0i64;
        for r in rows {
            let (before, after) = r?;
            let before_lines = line_count_bytes(&before);
            let after_lines = line_count_bytes(&after);
            if after_lines >= before_lines {
                added += after_lines - before_lines;
            } else {
                removed += before_lines - after_lines;
            }
        }
        Ok((added, removed))
    }

    /// Preview metadata for recommendations still visible in the world.
    pub fn proposal_meta_for_walk(
        &self,
        walk_id: &str,
    ) -> AppResult<HashMap<String, ProposalMeta>> {
        let mut stmt = self.conn.prepare(
            "SELECT object_id, id, summary, why, likely_paths_json, effort, status FROM code_proposals
             WHERE walk_id=?1 AND status IN ('ready','queued','discussing','implementing','failed')",
        )?;
        let rows = stmt.query_map(params![walk_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
            ))
        })?;
        let mut out = HashMap::new();
        for r in rows {
            let (object_id, proposal_id, summary, why, likely_paths_json, effort, status) = r?;
            let fail_reason = if status == "failed" {
                self.board_get_fact(walk_id, &format!("fail:{proposal_id}"))?
            } else {
                None
            };
            let likely_paths = parse_likely_paths_json(&likely_paths_json);
            let path = self.resolve_proposal_path(walk_id, &proposal_id)?;
            let (added_lines, removed_lines) = self.proposal_line_delta(&proposal_id)?;
            out.insert(
                object_id,
                ProposalMeta {
                    proposal_id,
                    summary,
                    path,
                    why,
                    effort,
                    likely_paths,
                    added_lines,
                    removed_lines,
                    fail_reason,
                },
            );
        }
        Ok(out)
    }

    /// Insert a ready recommendation + world object + board task. Returns false on revision drift / collide.
    pub fn insert_ready_proposal(
        &self,
        proposal: &CodeProposalRow,
        object: &ObjectRow,
    ) -> AppResult<bool> {
        let tx = self.conn.unchecked_transaction()?;
        let revision: i64 = tx
            .query_row(
                "SELECT COALESCE(workspace_revision, 0) FROM walks WHERE id=?1",
                params![proposal.walk_id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| AppError::NotFound("walk not found".into()))?;
        if revision != proposal.base_revision {
            return Ok(false);
        }
        let duplicate: i64 = tx.query_row(
            "SELECT COUNT(*) FROM code_proposals
             WHERE walk_id=?1 AND title=?2 AND status IN ('ready','queued','discussing','implementing')",
            params![proposal.walk_id, proposal.title],
            |r| r.get(0),
        )?;
        if duplicate > 0 {
            return Ok(false);
        }
        let inserted = tx.execute(
            "INSERT OR IGNORE INTO world_objects
             (id, walk_id, chunk_id, object_type, text, points, position_x, position_y, position_z, related_to, icon, command, status, collected)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,0)",
            params![
                object.id,
                object.walk_id,
                object.chunk_id,
                object.object_type,
                object.text,
                object.points,
                object.position_x,
                object.position_y,
                object.position_z,
                object.related_to,
                object.icon,
                object.command,
                object.status,
            ],
        )?;
        if inserted == 0 {
            return Ok(false);
        }
        let likely_paths_json = serde_json::to_string(&proposal.likely_paths)
            .map_err(|e| AppError::msg(e.to_string()))?;
        tx.execute(
            "INSERT INTO code_proposals
             (id, object_id, walk_id, base_revision, base_head, title, summary,
              why, likely_paths_json, effort, model, context_digest, status, created_at, updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
            params![
                proposal.id,
                proposal.object_id,
                proposal.walk_id,
                proposal.base_revision,
                proposal.base_head,
                proposal.title,
                proposal.summary,
                proposal.why,
                likely_paths_json,
                proposal.effort,
                proposal.model,
                proposal.context_digest,
                proposal.status,
                proposal.created_at,
                proposal.updated_at,
            ],
        )?;
        tx.execute(
            "INSERT INTO board_tasks(walk_id, proposal_id, title, status, ts) VALUES(?1,?2,?3,'open',?4)",
            params![
                proposal.walk_id,
                proposal.id,
                proposal.title,
                chrono::Utc::now().timestamp_millis()
            ],
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Mark one proposal (and its object) stale or failed.
    pub fn mark_proposal(&self, proposal_id: &str, status: &str, now: &str) -> AppResult<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE world_objects SET status=?1
             WHERE id=(SELECT object_id FROM code_proposals WHERE id=?2
               AND status IN ('ready','discussing','implementing','applying'))",
            params![status, proposal_id],
        )?;
        tx.execute(
            "UPDATE code_proposals SET status=?1, updated_at=?2 WHERE id=?3
             AND status IN ('ready','discussing','implementing','applying')",
            params![status, now, proposal_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Replace the walk's saved copies of accepted, uncommitted files.
    pub fn save_accepted_files(
        &self,
        walk_id: &str,
        files: &BTreeMap<String, Vec<u8>>,
    ) -> AppResult<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM accepted_files WHERE walk_id=?1",
            params![walk_id],
        )?;
        for (path, bytes) in files {
            tx.execute(
                "INSERT INTO accepted_files (walk_id, path, bytes) VALUES (?1,?2,?3)",
                params![walk_id, path, bytes],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn accepted_files(&self, walk_id: &str) -> AppResult<BTreeMap<String, Vec<u8>>> {
        let mut stmt = self
            .conn
            .prepare("SELECT path, bytes FROM accepted_files WHERE walk_id=?1")?;
        let rows = stmt.query_map(params![walk_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// After implement: insert applied ledger rows for each path and award points once.
    pub fn finalize_implement(
        &self,
        walk_id: &str,
        proposal_id: &str,
        object_id: &str,
        path_hashes: &BTreeMap<String, String>,
        base_revision: i64,
        points: i64,
        now: &str,
    ) -> AppResult<ApplyFinalized> {
        let tx = self.conn.unchecked_transaction()?;
        let status: String = tx
            .query_row(
                "SELECT status FROM code_proposals WHERE id=?1",
                params![proposal_id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| AppError::NotFound("proposal not found".into()))?;
        if matches!(status.as_str(), "done" | "applied") {
            let (score, pending, revision) = tx_score_and_pending(&tx, walk_id)?;
            return Ok(ApplyFinalized {
                points_awarded: 0,
                score,
                pending_count: pending,
                workspace_revision: revision,
                already_applied: true,
            });
        }
        for (path, hash) in path_hashes {
            let id = uuid::Uuid::new_v4().to_string();
            tx.execute(
                "INSERT INTO code_applications
                 (id, proposal_id, walk_id, object_id, target_path, before_bytes, after_bytes, before_hash, after_hash,
                  base_revision, state, points, batch_id, created_at, updated_at)
                 VALUES (?1,?2,?3,?4,?5,X'',X'',?6,?7,?8,'applied',0,NULL,?9,?9)",
                params![
                    id,
                    proposal_id,
                    walk_id,
                    object_id,
                    path,
                    hash,
                    hash,
                    base_revision,
                    now
                ],
            )?;
        }
        tx.execute(
            "DELETE FROM accepted_files WHERE walk_id=?1",
            params![walk_id],
        )?;
        tx.execute(
            "UPDATE walks SET score = score + ?1, workspace_revision = COALESCE(workspace_revision, 0) + 1,
                    recovery_status = NULL, updated_at=?2 WHERE id=?3",
            params![points, now, walk_id],
        )?;
        tx.execute(
            "UPDATE world_objects SET collected=1, status='done' WHERE id=?1",
            params![object_id],
        )?;
        tx.execute(
            "UPDATE code_proposals SET status='done', updated_at=?2 WHERE id=?1",
            params![proposal_id, now],
        )?;
        tx.execute(
            "UPDATE board_tasks SET status='done', owner=NULL, lease=NULL WHERE proposal_id=?1",
            params![proposal_id],
        )?;
        keep_ready_proposals(&tx, walk_id)?;
        let (score, pending, revision) = tx_score_and_pending(&tx, walk_id)?;
        tx.commit()?;
        Ok(ApplyFinalized {
            points_awarded: points,
            score,
            pending_count: pending,
            workspace_revision: revision,
            already_applied: false,
        })
    }

    pub fn set_proposal_status(&self, proposal_id: &str, status: &str, now: &str) -> AppResult<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE code_proposals SET status=?1, updated_at=?2 WHERE id=?3",
            params![status, now, proposal_id],
        )?;
        tx.execute(
            "UPDATE world_objects SET status=?1
             WHERE id=(SELECT object_id FROM code_proposals WHERE id=?2)",
            params![status, proposal_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    // ---------------------------------------------------------------- application journal

    fn applications_where(
        &self,
        walk_id: &str,
        predicate: &str,
    ) -> AppResult<Vec<CodeApplicationRow>> {
        let sql = format!(
            "SELECT {APPLICATION_COLUMNS} FROM code_applications
             WHERE walk_id=?1 AND {predicate} ORDER BY created_at ASC, rowid ASC"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params![walk_id], application_from_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Applied, not yet committed (includes members of an open batch), oldest first.
    pub fn applied_uncommitted_applications(
        &self,
        walk_id: &str,
    ) -> AppResult<Vec<CodeApplicationRow>> {
        self.applications_where(walk_id, "state='applied'")
    }

    /// Journals that need recovery: prepared (crash window) or blocked (retryable by re-check).
    pub fn unfinished_applications(&self, walk_id: &str) -> AppResult<Vec<CodeApplicationRow>> {
        self.applications_where(walk_id, "state IN ('prepared','blocked')")
    }

    /// Expected final content hash per path from all applied-uncommitted applications.
    pub fn applied_ledger(&self, walk_id: &str) -> AppResult<BTreeMap<String, String>> {
        let mut ledger = BTreeMap::new();
        for app in self.applied_uncommitted_applications(walk_id)? {
            ledger.insert(app.target_path, app.after_hash);
        }
        Ok(ledger)
    }

    pub fn last_applied_title(&self, walk_id: &str) -> AppResult<Option<String>> {
        self.conn
            .query_row(
                "SELECT p.title FROM code_applications a JOIN code_proposals p ON p.id = a.proposal_id
                 WHERE a.walk_id=?1 AND a.state IN ('applied','committed')
                 ORDER BY a.updated_at DESC, a.rowid DESC LIMIT 1",
                params![walk_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(AppError::from)
    }

    /// Bounded recent applied/committed proposal titles (+ short summary) for recommender memory.
    pub fn walk_memory_recent_applied(
        &self,
        walk_id: &str,
        limit: usize,
    ) -> AppResult<Vec<String>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT p.title, p.summary, MAX(a.updated_at) AS u
             FROM code_applications a
             JOIN code_proposals p ON p.id = a.proposal_id
             WHERE a.walk_id=?1 AND a.state IN ('applied','committed')
             GROUP BY p.id
             ORDER BY u DESC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![walk_id, limit as i64], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (title, summary) = r?;
            out.extend(memory_line(&title, &summary));
        }
        Ok(out)
    }

    /// Ideas the player collected that are waiting or being built, in build order.
    pub fn walk_memory_collected(&self, walk_id: &str, limit: usize) -> AppResult<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT p.title, p.summary FROM code_proposals p
             JOIN board_tasks t ON t.proposal_id = p.id
             WHERE p.walk_id=?1 AND p.status IN ('queued','discussing','implementing')
             ORDER BY t.ts, t.id
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![walk_id, limit as i64], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (title, summary) = r?;
            out.extend(memory_line(&title, &summary));
        }
        Ok(out)
    }

    /// Stale (fog-culled / superseded) and failed proposal titles — closest states to
    /// skipped / expired / cancelled. Bounded, newest first.
    pub fn walk_memory_skipped_or_failed(
        &self,
        walk_id: &str,
        limit: usize,
    ) -> AppResult<Vec<String>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT title, status FROM code_proposals
             WHERE walk_id=?1 AND status IN ('stale','failed')
             ORDER BY updated_at DESC, rowid DESC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![walk_id, limit as i64], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (title, status) = r?;
            let title = title.trim();
            if title.is_empty() {
                continue;
            }
            out.push(format!("{title} ({status})"));
        }
        Ok(out)
    }

    /// Failed verify / apply notes from board facts (`fail:` / `verify_fail:` + walk-level
    /// `follow_up`), newest first. Bounded for recommender walk memory.
    pub fn walk_memory_fail_notes(&self, walk_id: &str, limit: usize) -> AppResult<Vec<String>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT p.title, f.value, f.ts FROM board_facts f
             JOIN code_proposals p
               ON p.walk_id = f.walk_id
              AND (f.key = 'fail:' || p.id OR f.key = 'verify_fail:' || p.id)
             WHERE f.walk_id=?1
             ORDER BY f.ts DESC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![walk_id, limit as i64], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        let mut out = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for r in rows {
            let (title, reason) = r?;
            let title = title.trim();
            let reason: String = reason
                .chars()
                .filter(|c| !c.is_control())
                .collect::<String>()
                .trim()
                .chars()
                .take(160)
                .collect();
            if title.is_empty() || reason.is_empty() {
                continue;
            }
            let line = format!("{title}: {reason}");
            if seen.insert(line.clone()) {
                out.push(line);
            }
            if out.len() >= limit {
                break;
            }
        }
        if out.len() < limit {
            if let Some(follow) = self.board_get_fact(walk_id, "follow_up")? {
                let follow: String = follow
                    .chars()
                    .filter(|c| !c.is_control())
                    .collect::<String>()
                    .trim()
                    .chars()
                    .take(200)
                    .collect();
                if !follow.is_empty() && seen.insert(follow.clone()) {
                    out.push(follow);
                }
            }
        }
        Ok(out)
    }

    /// The write provably did not happen: drop the journal and make the proposal ready again.
    pub fn abort_prepared_application(&self, application_id: &str, now: &str) -> AppResult<()> {
        let tx = self.conn.unchecked_transaction()?;
        let sql = format!("SELECT {APPLICATION_COLUMNS} FROM code_applications WHERE id=?1");
        let Some(app) = tx
            .query_row(&sql, params![application_id], application_from_row)
            .optional()?
        else {
            return Ok(());
        };
        if app.state != "prepared" && app.state != "blocked" {
            return Ok(());
        }
        let revision: i64 = tx.query_row(
            "SELECT COALESCE(workspace_revision, 0) FROM walks WHERE id=?1",
            params![app.walk_id],
            |r| r.get(0),
        )?;
        let status = if revision == app.base_revision {
            "ready"
        } else {
            "stale"
        };
        tx.execute(
            "DELETE FROM code_applications WHERE id=?1",
            params![application_id],
        )?;
        tx.execute(
            "UPDATE code_proposals SET status=?1, updated_at=?2 WHERE id=?3",
            params![status, now, app.proposal_id],
        )?;
        tx.execute(
            "UPDATE world_objects SET status=?1 WHERE id=?2",
            params![status, app.object_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Ambiguous state: keep the journal (and recovery bytes) and surface guidance.
    pub fn block_application(
        &self,
        application_id: &str,
        reason: &str,
        now: &str,
    ) -> AppResult<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE code_applications SET state='blocked', updated_at=?2
             WHERE id=?1 AND state IN ('prepared','blocked')",
            params![application_id, now],
        )?;
        tx.execute(
            "UPDATE walks SET recovery_status=?1
             WHERE id=(SELECT walk_id FROM code_applications WHERE id=?2)",
            params![reason, application_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Verified write: award points once, collect the object, bump the revision, stale the rest.
    pub fn finalize_application(
        &self,
        application_id: &str,
        points: i64,
        now: &str,
    ) -> AppResult<ApplyFinalized> {
        let tx = self.conn.unchecked_transaction()?;
        let sql = format!("SELECT {APPLICATION_COLUMNS} FROM code_applications WHERE id=?1");
        let app = tx
            .query_row(&sql, params![application_id], application_from_row)
            .optional()?
            .ok_or_else(|| AppError::NotFound("application not found".into()))?;
        match app.state.as_str() {
            "applied" | "committed" | "resolved" => {
                let (score, pending, revision) = tx_score_and_pending(&tx, &app.walk_id)?;
                return Ok(ApplyFinalized {
                    points_awarded: 0,
                    score,
                    pending_count: pending,
                    workspace_revision: revision,
                    already_applied: true,
                });
            }
            "prepared" | "blocked" => {}
            other => {
                return Err(AppError::msg(format!(
                    "application in state {other} cannot be finalized"
                )))
            }
        }
        let updated = tx.execute(
            "UPDATE code_applications SET state='applied', points=?2, updated_at=?3
             WHERE id=?1 AND state IN ('prepared','blocked')",
            params![application_id, points, now],
        )?;
        if updated == 1 {
            tx.execute(
                "UPDATE walks SET score = score + ?1, workspace_revision = COALESCE(workspace_revision, 0) + 1,
                        recovery_status = NULL, updated_at=?2 WHERE id=?3",
                params![points, now, app.walk_id],
            )?;
            tx.execute(
                "UPDATE world_objects SET collected=1, status='applied' WHERE id=?1",
                params![app.object_id],
            )?;
            tx.execute(
                "UPDATE code_proposals SET status='applied', updated_at=?2 WHERE id=?1",
                params![app.proposal_id, now],
            )?;
            stale_ready_proposals(&tx, &app.walk_id, now)?;
        }
        let (score, pending, revision) = tx_score_and_pending(&tx, &app.walk_id)?;
        tx.commit()?;
        Ok(ApplyFinalized {
            points_awarded: if updated == 1 { points } else { 0 },
            score,
            pending_count: pending,
            workspace_revision: revision,
            already_applied: updated == 0,
        })
    }

    // ---------------------------------------------------------------- commit batches

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn get_commit_batch(&self, id: &str) -> AppResult<Option<CodeCommitBatchRow>> {
        let sql = format!("SELECT {BATCH_COLUMNS} FROM code_commit_batches WHERE id=?1");
        self.conn
            .query_row(&sql, params![id], batch_from_row)
            .optional()
            .map_err(AppError::from)
    }

    /// Batches that were frozen but not yet finalized (retryable or needing reconciliation).
    pub fn open_commit_batches(&self, walk_id: &str) -> AppResult<Vec<CodeCommitBatchRow>> {
        let sql = format!(
            "SELECT {BATCH_COLUMNS} FROM code_commit_batches
             WHERE walk_id=?1 AND state IN ('frozen','committing','blocked')
             ORDER BY created_at ASC, rowid ASC"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params![walk_id], batch_from_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Freeze all unbatched applied applications into one stable batch. Only paths in
    /// `dirty_paths` (actually modified relative to HEAD) are expected in the commit; paths whose
    /// edits cancelled out stay in the ledger but are not committed.
    /// Fails if nothing is freezable or no path is dirty.
    pub fn freeze_commit_batch(
        &self,
        walk_id: &str,
        repository_id: &str,
        expected_parent: &str,
        expected_ref: &str,
        action_id: Option<&str>,
        dirty_paths: &HashSet<String>,
        now: &str,
    ) -> AppResult<CodeCommitBatchRow> {
        let tx = self.conn.unchecked_transaction()?;
        let open: i64 = tx.query_row(
            "SELECT COUNT(*) FROM code_commit_batches WHERE walk_id=?1 AND state IN ('frozen','committing','blocked')",
            params![walk_id],
            |r| r.get(0),
        )?;
        if open > 0 {
            return Err(AppError::msg("a commit batch is already open"));
        }
        let sql = format!(
            "SELECT {APPLICATION_COLUMNS} FROM code_applications
             WHERE walk_id=?1 AND state='applied' AND batch_id IS NULL ORDER BY created_at ASC, rowid ASC"
        );
        let apps: Vec<CodeApplicationRow> = {
            let mut stmt = tx.prepare(&sql)?;
            let rows = stmt.query_map(params![walk_id], application_from_row)?;
            let mut v = Vec::new();
            for r in rows {
                v.push(r?);
            }
            v
        };
        if apps.is_empty() {
            return Err(AppError::ActionFailed(
                "no applied changes to commit".into(),
            ));
        }
        let mut final_hashes: BTreeMap<String, String> = BTreeMap::new();
        for app in &apps {
            final_hashes.insert(app.target_path.clone(), app.after_hash.clone());
        }
        final_hashes.retain(|path, _| dirty_paths.contains(path));
        if final_hashes.is_empty() {
            return Err(AppError::ActionFailed(
                "applied edits cancelled out; nothing to commit".into(),
            ));
        }
        let paths: Vec<String> = final_hashes.keys().cloned().collect();
        let batch = CodeCommitBatchRow {
            id: uuid::Uuid::new_v4().to_string(),
            walk_id: walk_id.to_string(),
            repository_id: repository_id.to_string(),
            expected_parent: expected_parent.to_string(),
            expected_ref: expected_ref.to_string(),
            expected_paths: paths,
            expected_hashes: final_hashes,
            state: "frozen".into(),
            commit_hash: None,
            error_message: None,
            points_awarded: 0,
            action_id: action_id.map(|s| s.to_string()),
            created_at: now.to_string(),
            updated_at: now.to_string(),
        };
        tx.execute(
            "INSERT INTO code_commit_batches
             (id, walk_id, repository_id, expected_parent, expected_ref, expected_paths_json, expected_hashes_json,
              state, commit_hash, error_message, points_awarded, action_id, created_at, updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,NULL,NULL,0,?9,?10,?11)",
            params![
                batch.id,
                batch.walk_id,
                batch.repository_id,
                batch.expected_parent,
                batch.expected_ref,
                serde_json::to_string(&batch.expected_paths)?,
                serde_json::to_string(&batch.expected_hashes)?,
                batch.state,
                batch.action_id,
                batch.created_at,
                batch.updated_at,
            ],
        )?;
        for app in &apps {
            tx.execute(
                "INSERT INTO code_commit_members (batch_id, application_id) VALUES (?1, ?2)",
                params![batch.id, app.id],
            )?;
            tx.execute(
                "UPDATE code_applications SET batch_id=?1, updated_at=?3 WHERE id=?2",
                params![batch.id, app.id, now],
            )?;
        }
        tx.commit()?;
        Ok(batch)
    }

    /// Edits cancelled out to a clean tree: resolve the ledger without a commit or bonus.
    pub fn resolve_net_zero_applications(&self, walk_id: &str, now: &str) -> AppResult<usize> {
        Ok(self.conn.execute(
            "UPDATE code_applications SET state='resolved', updated_at=?2
             WHERE walk_id=?1 AND state='applied' AND batch_id IS NULL",
            params![walk_id, now],
        )?)
    }

    pub fn set_commit_batch_state(
        &self,
        batch_id: &str,
        state: &str,
        error: Option<&str>,
        now: &str,
    ) -> AppResult<()> {
        self.conn.execute(
            "UPDATE code_commit_batches SET state=?1, error_message=?2, updated_at=?3
             WHERE id=?4 AND state != 'committed'",
            params![state, error, now, batch_id],
        )?;
        Ok(())
    }

    /// Verified commit: mark members committed, award the bonus once, advance HEAD/revision and
    /// reset the reusable Commit portal to `available`.
    pub fn finalize_commit_batch(
        &self,
        batch_id: &str,
        commit_hash: &str,
        points: i64,
        now: &str,
    ) -> AppResult<CommitFinalized> {
        let tx = self.conn.unchecked_transaction()?;
        let sql = format!("SELECT {BATCH_COLUMNS} FROM code_commit_batches WHERE id=?1");
        let batch = tx
            .query_row(&sql, params![batch_id], batch_from_row)
            .optional()?
            .ok_or_else(|| AppError::NotFound("commit batch not found".into()))?;
        if batch.state == "committed" {
            let (score, pending, revision) = tx_score_and_pending(&tx, &batch.walk_id)?;
            return Ok(CommitFinalized {
                points_awarded: 0,
                score,
                pending_count: pending,
                workspace_revision: revision,
                already_committed: true,
            });
        }
        tx.execute(
            "UPDATE code_commit_batches SET state='committed', commit_hash=?2, points_awarded=?3,
                    error_message=NULL, updated_at=?4 WHERE id=?1",
            params![batch_id, commit_hash, points, now],
        )?;
        tx.execute(
            "UPDATE code_applications SET state='committed', updated_at=?2
             WHERE id IN (SELECT application_id FROM code_commit_members WHERE batch_id=?1)
               AND state='applied'",
            params![batch_id, now],
        )?;
        tx.execute(
            "UPDATE walks SET score = score + ?1, workspace_revision = COALESCE(workspace_revision, 0) + 1,
                    expected_head=?2, recovery_status=NULL, updated_at=?3 WHERE id=?4",
            params![points, commit_hash, now, batch.walk_id],
        )?;
        keep_ready_proposals(&tx, &batch.walk_id)?;
        if let Some(action_id) = &batch.action_id {
            tx.execute(
                "UPDATE world_objects SET status='available', collected=0 WHERE id=?1",
                params![action_id],
            )?;
        }
        let (score, pending, revision) = tx_score_and_pending(&tx, &batch.walk_id)?;
        tx.commit()?;
        Ok(CommitFinalized {
            points_awarded: points,
            score,
            pending_count: pending,
            workspace_revision: revision,
            already_committed: false,
        })
    }

    /// Reset a reusable action portal to `available`.
    pub fn reset_action_available(&self, action_id: &str) -> AppResult<()> {
        self.conn.execute(
            "UPDATE world_objects SET status='available', collected=0 WHERE id=?1",
            params![action_id],
        )?;
        Ok(())
    }

    // ---------------------------------------------------------------- generation jobs

    /// Claim a generation job for `(walk, revision, chunk)`. `None` means do not generate now
    /// (already running/done, cooling down, or out of attempts).
    pub fn claim_generation_job(
        &self,
        walk_id: &str,
        revision: i64,
        chunk_x: i32,
        chunk_z: i32,
        now: &str,
        max_attempts: i64,
        stale_running_after_secs: i64,
        reclaim_done: bool,
    ) -> AppResult<Option<String>> {
        let tx = self.conn.unchecked_transaction()?;
        if !reclaim_done {
            // At most one successful generation per revision unless the map is empty again.
            let done: i64 = tx.query_row(
                "SELECT COUNT(*) FROM generation_jobs WHERE walk_id=?1 AND workspace_revision=?2 AND state='done'",
                params![walk_id, revision],
                |r| r.get(0),
            )?;
            if done > 0 {
                return Ok(None);
            }
        }
        let existing: Option<GenerationJobRow> = tx
            .query_row(
                "SELECT id, walk_id, workspace_revision, chunk_x, chunk_z, attempts, state, error_message, retry_after, created_at, updated_at
                 FROM generation_jobs WHERE walk_id=?1 AND workspace_revision=?2 AND chunk_x=?3 AND chunk_z=?4",
                params![walk_id, revision, chunk_x, chunk_z],
                |r| {
                    Ok(GenerationJobRow {
                        id: r.get(0)?,
                        walk_id: r.get(1)?,
                        workspace_revision: r.get(2)?,
                        chunk_x: r.get(3)?,
                        chunk_z: r.get(4)?,
                        attempts: r.get(5)?,
                        state: r.get(6)?,
                        error_message: r.get(7)?,
                        retry_after: r.get(8)?,
                        created_at: r.get(9)?,
                        updated_at: r.get(10)?,
                    })
                },
            )
            .optional()?;
        let now_dt =
            chrono::DateTime::parse_from_rfc3339(now).map_err(|e| AppError::msg(e.to_string()))?;
        let id = match existing {
            None => {
                let id = uuid::Uuid::new_v4().to_string();
                tx.execute(
                    "INSERT INTO generation_jobs
                     (id, walk_id, workspace_revision, chunk_x, chunk_z, attempts, state, error_message, retry_after, created_at, updated_at)
                     VALUES (?1,?2,?3,?4,?5,1,'running',NULL,NULL,?6,?6)",
                    params![id, walk_id, revision, chunk_x, chunk_z, now],
                )?;
                id
            }
            Some(job) => {
                let reclaim_done_job = job.state == "done" && reclaim_done;
                let claimable = match job.state.as_str() {
                    // Endless fog refill: allow re-running a done job whenever the ring is under target.
                    "done" => reclaim_done,
                    "running" => chrono::DateTime::parse_from_rfc3339(&job.updated_at)
                        .map(|t| (now_dt - t).num_seconds() >= stale_running_after_secs)
                        .unwrap_or(true),
                    _ => {
                        job.attempts < max_attempts
                            && job
                                .retry_after
                                .as_deref()
                                .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
                                .map(|t| now_dt >= t)
                                .unwrap_or(true)
                    }
                };
                if !claimable {
                    return Ok(None);
                }
                if reclaim_done_job {
                    tx.execute(
                        "UPDATE generation_jobs SET state='running', attempts=1, error_message=NULL, retry_after=NULL, updated_at=?2 WHERE id=?1",
                        params![job.id, now],
                    )?;
                } else {
                    tx.execute(
                        "UPDATE generation_jobs SET state='running', attempts=attempts+1, updated_at=?2 WHERE id=?1",
                        params![job.id, now],
                    )?;
                }
                job.id
            }
        };
        tx.commit()?;
        Ok(Some(id))
    }

    pub fn finish_generation_job(
        &self,
        job_id: &str,
        state: &str,
        error: Option<&str>,
        retry_after: Option<&str>,
        now: &str,
    ) -> AppResult<()> {
        self.conn.execute(
            "UPDATE generation_jobs SET state=?1, error_message=?2, retry_after=?3, updated_at=?4 WHERE id=?5",
            params![state, error, retry_after, now, job_id],
        )?;
        Ok(())
    }

    /// Explicit retry: allow failed jobs for this walk/revision to run again.
    pub fn reset_failed_generation_jobs(&self, walk_id: &str, revision: i64) -> AppResult<()> {
        self.conn.execute(
            "UPDATE generation_jobs SET attempts=0, retry_after=NULL
             WHERE walk_id=?1 AND workspace_revision=?2 AND state='failed'",
            params![walk_id, revision],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod proposal_preview_path_tests {
    use super::*;
    use crate::persistence::{Database, RepositoryRow, WalkRow};
    use tempfile::tempdir;

    fn test_db() -> (tempfile::TempDir, Database) {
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

    #[test]
    fn format_path_labels() {
        assert_eq!(format_proposal_path_label(&[]), "");
        assert_eq!(
            format_proposal_path_label(&["src/main.rs".into()]),
            "src/main.rs"
        );
        assert_eq!(
            format_proposal_path_label(&["a.rs".into(), "b.rs".into()]),
            "a.rs, b.rs"
        );
        assert_eq!(
            format_proposal_path_label(&["a".into(), "b".into(), "c".into(), "d".into()]),
            "a, +3 more"
        );
    }

    #[test]
    fn resolve_path_from_agreed_plan_fact() {
        let (_dir, db) = test_db();
        let proposal_id = "prop1";
        let plan = serde_json::json!({
            "goal": "add handler",
            "steps": ["wire route"],
            "paths": ["src/api.rs", "src/main.rs"],
            "verify": [],
        });
        db.board_set_fact(
            "walk1",
            &format!("plan:{proposal_id}"),
            &plan.to_string(),
            "test",
        )
        .unwrap();
        let label = db.resolve_proposal_path("walk1", proposal_id).unwrap();
        assert_eq!(label, "src/api.rs, src/main.rs");
    }

    fn seed_proposal(db: &Database, id: &str, title: &str, status: &str) {
        let now = "2026-01-01T00:00:00Z";
        let object_id = format!("obj-{id}");
        db.conn
            .execute(
                "INSERT OR IGNORE INTO world_chunks (id, walk_id, chunk_x, chunk_z, generated_at)
                 VALUES ('c0','walk1',0,0,?1)",
                params![now],
            )
            .unwrap();
        db.conn
            .execute(
                "INSERT INTO world_objects
                 (id, walk_id, chunk_id, object_type, text, points, position_x, position_y, position_z,
                  related_to, icon, command, status, collected)
                 VALUES (?1,'walk1','c0','proposal',?2,10,0,0,0,'[]',NULL,NULL,?3,0)",
                params![object_id, title, status],
            )
            .unwrap();
        db.conn
            .execute(
                "INSERT INTO code_proposals
                 (id, object_id, walk_id, base_revision, base_head, title, summary,
                  why, likely_paths_json, effort, model, context_digest, status, created_at, updated_at)
                 VALUES (?1,?2,'walk1',0,?3,?4,'summary', '', '[]', '', 'test', 'd', ?5, ?6, ?6)",
                params![id, object_id, "0".repeat(40), title, status, now],
            )
            .unwrap();
    }

    #[test]
    fn walk_memory_queries_applied_stale_failed_and_notes() {
        let (_dir, db) = test_db();
        seed_proposal(&db, "p-applied", "Applied nav", "done");
        seed_proposal(&db, "p-stale", "Fog culled", "stale");
        seed_proposal(&db, "p-failed", "Broken verify", "failed");

        db.conn
            .execute(
                "INSERT INTO code_applications
                 (id, proposal_id, walk_id, object_id, target_path, before_bytes, after_bytes,
                  before_hash, after_hash, base_revision, state, points, batch_id, created_at, updated_at)
                 VALUES ('a1','p-applied','walk1','obj-p-applied','src/a.rs',X'',X'',
                         'h','h',0,'applied',0,NULL,'2026-01-01T00:00:01Z','2026-01-01T00:00:01Z')",
                [],
            )
            .unwrap();
        db.board_set_fact("walk1", "fail:p-failed", "cargo test failed", "system")
            .unwrap();

        let applied = db.walk_memory_recent_applied("walk1", 8).unwrap();
        assert_eq!(applied.len(), 1);
        assert!(applied[0].starts_with("Applied nav"));

        let skipped = db.walk_memory_skipped_or_failed("walk1", 8).unwrap();
        assert!(skipped
            .iter()
            .any(|t| t.contains("Fog culled") && t.contains("stale")));
        assert!(skipped
            .iter()
            .any(|t| t.contains("Broken verify") && t.contains("failed")));

        let notes = db.walk_memory_fail_notes("walk1", 6).unwrap();
        assert_eq!(notes, vec!["Broken verify: cargo test failed".to_string()]);

        assert!(db
            .walk_memory_recent_applied("walk1", 0)
            .unwrap()
            .is_empty());
    }
}
