use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryRow {
    pub id: String,
    pub path: String,
    pub branch: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WalkRow {
    pub id: String,
    pub repository_id: String,
    pub seed: String,
    pub score: i64,
    pub distance: f64,
    pub position_x: f64,
    pub position_y: f64,
    pub position_z: f64,
    pub created_at: String,
    pub updated_at: String,
    pub pinned_ref: Option<String>,
    pub expected_head: Option<String>,
    pub workspace_revision: i64,
    pub consent_upload: bool,
    pub consent_apply: bool,
    pub consent_commit: bool,
    pub coding_paused: bool,
    pub generation_status: Option<String>,
    pub recovery_status: Option<String>,
}

/// The only walk mode that exists; stored in `walks.mode` and enforced when loading rows.
pub const MODE_CODING: &str = "coding";

impl WalkRow {
    /// A new coding walk pinned to the enrolled checkout. Callers must have verified that the
    /// player gave all three consents (send source, apply edits, create local commits).
    pub fn new_coding(
        id: String,
        repository_id: String,
        seed: String,
        pinned_ref: String,
        expected_head: String,
        now: &str,
    ) -> Self {
        Self {
            id,
            repository_id,
            seed,
            score: 0,
            distance: 0.0,
            position_x: 0.0,
            position_y: 0.0,
            position_z: 0.0,
            created_at: now.to_string(),
            updated_at: now.to_string(),
            pinned_ref: Some(pinned_ref),
            expected_head: Some(expected_head),
            workspace_revision: 0,
            consent_upload: true,
            consent_apply: true,
            consent_commit: true,
            coding_paused: false,
            generation_status: None,
            recovery_status: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChunkRow {
    pub id: String,
    pub walk_id: String,
    pub chunk_x: i32,
    pub chunk_z: i32,
    pub generated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectRow {
    pub id: String,
    pub walk_id: String,
    pub chunk_id: String,
    pub object_type: String,
    pub text: String,
    pub points: i64,
    pub position_x: f64,
    pub position_y: f64,
    pub position_z: f64,
    pub related_to: String,
    pub icon: Option<String>,
    pub command: Option<String>,
    pub status: Option<String>,
    pub collected: bool,
}

/// Recommendation task spawned by the recommender agent (no file payload).
#[derive(Debug, Clone)]
pub struct CodeProposalRow {
    pub id: String,
    pub object_id: String,
    pub walk_id: String,
    pub base_revision: i64,
    pub base_head: String,
    pub title: String,
    pub summary: String,
    /// Why this task now (optional; empty on older rows).
    pub why: String,
    /// Repo-relative paths the recommender expects to touch (validated, may be empty).
    pub likely_paths: Vec<String>,
    /// Relative size hint: `S`, `M`, or empty when unknown / older rows.
    pub effort: String,
    pub model: String,
    pub context_digest: String,
    /// ready | discussing | implementing | done | applied | stale | failed
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
}

/// Read-only metadata exposed to the webview for a visible proposal object.
#[derive(Debug, Clone)]
pub struct ProposalMeta {
    pub proposal_id: String,
    pub summary: String,
    pub path: String,
    pub why: String,
    pub effort: String,
    pub likely_paths: Vec<String>,
    pub added_lines: i64,
    pub removed_lines: i64,
    pub fail_reason: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardMessage {
    pub id: i64,
    pub walk_id: String,
    pub ts: i64,
    pub agent: String,
    pub channel: String,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct BoardTask {
    pub id: i64,
    pub walk_id: String,
    pub proposal_id: String,
    pub title: String,
    pub status: String,
    pub owner: Option<String>,
    pub lease: Option<i64>,
    pub ts: i64,
}

/// Journal of one proposal applied to the working tree.
#[derive(Debug, Clone)]
pub struct CodeApplicationRow {
    pub id: String,
    pub proposal_id: String,
    pub walk_id: String,
    pub object_id: String,
    pub target_path: String,
    pub before_bytes: Vec<u8>,
    pub after_bytes: Vec<u8>,
    pub before_hash: String,
    pub after_hash: String,
    pub base_revision: i64,
    /// prepared | applied | committed | blocked | resolved
    pub state: String,
    pub points: i64,
    pub batch_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone)]
#[allow(dead_code)] // mirrors the table; some fields are only used in tests
pub struct CodeCommitBatchRow {
    pub id: String,
    pub walk_id: String,
    pub repository_id: String,
    pub expected_parent: String,
    pub expected_ref: String,
    pub expected_paths: Vec<String>,
    /// path -> sha256 hex of final file bytes
    pub expected_hashes: std::collections::BTreeMap<String, String>,
    /// frozen | committing | blocked | committed
    pub state: String,
    pub commit_hash: Option<String>,
    pub error_message: Option<String>,
    pub points_awarded: i64,
    pub action_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone)]
#[allow(dead_code)] // mirrors the table; some fields are only used in tests
pub struct GenerationJobRow {
    pub id: String,
    pub walk_id: String,
    pub workspace_revision: i64,
    pub chunk_x: i32,
    pub chunk_z: i32,
    pub attempts: i64,
    /// running | done | failed
    pub state: String,
    pub error_message: Option<String>,
    pub retry_after: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// Authoritative result of finalizing one application.
#[derive(Debug, Clone)]
pub struct ApplyFinalized {
    pub points_awarded: i64,
    pub score: i64,
    pub pending_count: i64,
    pub workspace_revision: i64,
    pub already_applied: bool,
}

/// Authoritative result of finalizing one commit batch.
#[derive(Debug, Clone)]
#[allow(dead_code)] // mirrors the table; some fields are only used in tests
pub struct CommitFinalized {
    pub points_awarded: i64,
    pub score: i64,
    pub pending_count: i64,
    pub workspace_revision: i64,
    pub already_committed: bool,
}

/// An idea and where it sits on the map, as the recommender sees it.
#[derive(Debug, Clone)]
pub struct PlacedIdea {
    /// `Title — summary`
    pub line: String,
    /// "on the map", "collected" or "built"
    pub state: &'static str,
    pub x: f64,
    pub z: f64,
}
