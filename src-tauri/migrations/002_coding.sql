-- Coding walk-to-code schema (additive). Applied when PRAGMA user_version < 2.

ALTER TABLE walks ADD COLUMN mode TEXT NOT NULL DEFAULT 'legacy_text';
ALTER TABLE walks ADD COLUMN pinned_ref TEXT;
ALTER TABLE walks ADD COLUMN expected_head TEXT;
ALTER TABLE walks ADD COLUMN workspace_revision INTEGER NOT NULL DEFAULT 0;
ALTER TABLE walks ADD COLUMN consent_upload INTEGER NOT NULL DEFAULT 0;
ALTER TABLE walks ADD COLUMN consent_apply INTEGER NOT NULL DEFAULT 0;
ALTER TABLE walks ADD COLUMN consent_commit INTEGER NOT NULL DEFAULT 0;
ALTER TABLE walks ADD COLUMN coding_paused INTEGER NOT NULL DEFAULT 0;
ALTER TABLE walks ADD COLUMN generation_status TEXT;
ALTER TABLE walks ADD COLUMN recovery_status TEXT;

CREATE TABLE IF NOT EXISTS code_proposals (
  id TEXT PRIMARY KEY NOT NULL,
  object_id TEXT NOT NULL UNIQUE REFERENCES world_objects(id) ON DELETE CASCADE,
  walk_id TEXT NOT NULL REFERENCES walks(id) ON DELETE CASCADE,
  base_revision INTEGER NOT NULL,
  base_head TEXT NOT NULL,
  title TEXT NOT NULL,
  summary TEXT NOT NULL,
  path TEXT NOT NULL,
  before_hash TEXT NOT NULL,
  after_hash TEXT NOT NULL,
  before_bytes BLOB NOT NULL,
  replacement_bytes BLOB NOT NULL,
  added_lines INTEGER NOT NULL DEFAULT 0,
  removed_lines INTEGER NOT NULL DEFAULT 0,
  model TEXT NOT NULL,
  context_digest TEXT NOT NULL,
  status TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_code_proposals_walk ON code_proposals(walk_id, status);

CREATE TABLE IF NOT EXISTS code_applications (
  id TEXT PRIMARY KEY NOT NULL,
  proposal_id TEXT NOT NULL UNIQUE REFERENCES code_proposals(id),
  walk_id TEXT NOT NULL REFERENCES walks(id) ON DELETE CASCADE,
  object_id TEXT NOT NULL,
  target_path TEXT NOT NULL,
  before_bytes BLOB NOT NULL,
  after_bytes BLOB NOT NULL,
  before_hash TEXT NOT NULL,
  after_hash TEXT NOT NULL,
  base_revision INTEGER NOT NULL,
  state TEXT NOT NULL,
  points INTEGER NOT NULL DEFAULT 0,
  batch_id TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_code_applications_walk_state
  ON code_applications(walk_id, state);

CREATE TABLE IF NOT EXISTS code_commit_batches (
  id TEXT PRIMARY KEY NOT NULL,
  walk_id TEXT NOT NULL REFERENCES walks(id) ON DELETE CASCADE,
  repository_id TEXT NOT NULL,
  expected_parent TEXT NOT NULL,
  expected_ref TEXT NOT NULL,
  expected_paths_json TEXT NOT NULL,
  expected_hashes_json TEXT NOT NULL,
  state TEXT NOT NULL,
  commit_hash TEXT,
  error_message TEXT,
  points_awarded INTEGER NOT NULL DEFAULT 0,
  action_id TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS code_commit_members (
  batch_id TEXT NOT NULL REFERENCES code_commit_batches(id) ON DELETE CASCADE,
  application_id TEXT NOT NULL REFERENCES code_applications(id),
  PRIMARY KEY (batch_id, application_id),
  UNIQUE(application_id)
);

CREATE TABLE IF NOT EXISTS generation_jobs (
  id TEXT PRIMARY KEY NOT NULL,
  walk_id TEXT NOT NULL REFERENCES walks(id) ON DELETE CASCADE,
  workspace_revision INTEGER NOT NULL,
  chunk_x INTEGER NOT NULL,
  chunk_z INTEGER NOT NULL,
  attempts INTEGER NOT NULL DEFAULT 0,
  state TEXT NOT NULL,
  error_message TEXT,
  retry_after TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  UNIQUE(walk_id, workspace_revision, chunk_x, chunk_z)
);
