-- Recommender → council → implement: walk-scoped agent board and recommendation-shaped proposals.
PRAGMA foreign_keys = OFF;

CREATE TABLE IF NOT EXISTS board_msgs (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  walk_id TEXT NOT NULL,
  ts INTEGER NOT NULL,
  agent TEXT NOT NULL,
  channel TEXT NOT NULL,
  text TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_board_msgs_walk ON board_msgs(walk_id, id);

CREATE TABLE IF NOT EXISTS board_agents (
  walk_id TEXT NOT NULL,
  name TEXT NOT NULL,
  seen INTEGER NOT NULL DEFAULT 0,
  cursor INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (walk_id, name)
);

CREATE TABLE IF NOT EXISTS board_facts (
  walk_id TEXT NOT NULL,
  key TEXT NOT NULL,
  value TEXT NOT NULL,
  agent TEXT NOT NULL,
  ts INTEGER NOT NULL,
  PRIMARY KEY (walk_id, key)
);

-- Rebuild proposals as recommendations (no path/replacement payload).
CREATE TABLE code_proposals_v4 (
  id TEXT PRIMARY KEY NOT NULL,
  object_id TEXT NOT NULL UNIQUE,
  walk_id TEXT NOT NULL,
  base_revision INTEGER NOT NULL,
  base_head TEXT NOT NULL,
  title TEXT NOT NULL,
  summary TEXT NOT NULL,
  model TEXT NOT NULL,
  context_digest TEXT NOT NULL,
  status TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

INSERT INTO code_proposals_v4
  (id, object_id, walk_id, base_revision, base_head, title, summary, model, context_digest, status, created_at, updated_at)
SELECT id, object_id, walk_id, base_revision, base_head, title, summary, model, context_digest, status, created_at, updated_at
FROM code_proposals;

CREATE TABLE code_applications_v4 (
  id TEXT PRIMARY KEY NOT NULL,
  proposal_id TEXT NOT NULL,
  walk_id TEXT NOT NULL,
  object_id TEXT NOT NULL,
  target_path TEXT NOT NULL,
  before_bytes BLOB NOT NULL DEFAULT X'',
  after_bytes BLOB NOT NULL DEFAULT X'',
  before_hash TEXT NOT NULL,
  after_hash TEXT NOT NULL,
  base_revision INTEGER NOT NULL,
  state TEXT NOT NULL,
  points INTEGER NOT NULL DEFAULT 0,
  batch_id TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

INSERT INTO code_applications_v4
  (id, proposal_id, walk_id, object_id, target_path, before_bytes, after_bytes, before_hash, after_hash,
   base_revision, state, points, batch_id, created_at, updated_at)
SELECT id, proposal_id, walk_id, object_id, target_path, before_bytes, after_bytes, before_hash, after_hash,
       base_revision, state, points, batch_id, created_at, updated_at
FROM code_applications;

CREATE TABLE code_commit_members_v4 (
  batch_id TEXT NOT NULL,
  application_id TEXT NOT NULL,
  PRIMARY KEY (batch_id, application_id),
  UNIQUE(application_id)
);
INSERT INTO code_commit_members_v4 SELECT * FROM code_commit_members;

DROP TABLE code_commit_members;
DROP TABLE code_applications;
DROP TABLE code_proposals;

ALTER TABLE code_proposals_v4 RENAME TO code_proposals;
ALTER TABLE code_applications_v4 RENAME TO code_applications;
ALTER TABLE code_commit_members_v4 RENAME TO code_commit_members;

CREATE INDEX IF NOT EXISTS idx_code_proposals_walk ON code_proposals(walk_id, status);
CREATE INDEX IF NOT EXISTS idx_code_applications_walk_state ON code_applications(walk_id, state);

CREATE TABLE IF NOT EXISTS board_tasks (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  walk_id TEXT NOT NULL,
  proposal_id TEXT NOT NULL UNIQUE,
  title TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'open',
  owner TEXT,
  lease INTEGER,
  ts INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_board_tasks_walk ON board_tasks(walk_id, status);

CREATE TABLE IF NOT EXISTS board_locks (
  walk_id TEXT NOT NULL,
  path TEXT NOT NULL,
  task_id INTEGER NOT NULL,
  until INTEGER NOT NULL,
  PRIMARY KEY (walk_id, path)
);
CREATE INDEX IF NOT EXISTS idx_board_locks_walk ON board_locks(walk_id);

PRAGMA foreign_keys = ON;
