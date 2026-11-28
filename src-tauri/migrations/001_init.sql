PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS repositories (
  id TEXT PRIMARY KEY NOT NULL,
  path TEXT NOT NULL UNIQUE,
  branch TEXT NOT NULL,
  authorized_commits INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS walks (
  id TEXT PRIMARY KEY NOT NULL,
  repository_id TEXT NOT NULL REFERENCES repositories(id),
  seed TEXT NOT NULL,
  score INTEGER NOT NULL DEFAULT 0,
  distance REAL NOT NULL DEFAULT 0,
  position_x REAL NOT NULL DEFAULT 0,
  position_y REAL NOT NULL DEFAULT 0,
  position_z REAL NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS world_chunks (
  id TEXT PRIMARY KEY NOT NULL,
  walk_id TEXT NOT NULL REFERENCES walks(id) ON DELETE CASCADE,
  chunk_x INTEGER NOT NULL,
  chunk_z INTEGER NOT NULL,
  generated_at TEXT NOT NULL,
  UNIQUE(walk_id, chunk_x, chunk_z)
);

CREATE TABLE IF NOT EXISTS world_objects (
  id TEXT PRIMARY KEY NOT NULL,
  walk_id TEXT NOT NULL REFERENCES walks(id) ON DELETE CASCADE,
  chunk_id TEXT NOT NULL REFERENCES world_chunks(id) ON DELETE CASCADE,
  object_type TEXT NOT NULL,
  text TEXT NOT NULL,
  points INTEGER NOT NULL,
  position_x REAL NOT NULL,
  position_y REAL NOT NULL,
  position_z REAL NOT NULL,
  related_to TEXT NOT NULL DEFAULT '[]',
  icon TEXT,
  command TEXT,
  status TEXT,
  collected INTEGER NOT NULL DEFAULT 0,
  UNIQUE(walk_id, text, position_x, position_z)
);

CREATE TABLE IF NOT EXISTS collections (
  id TEXT PRIMARY KEY NOT NULL,
  walk_id TEXT NOT NULL REFERENCES walks(id) ON DELETE CASCADE,
  object_id TEXT NOT NULL REFERENCES world_objects(id),
  text TEXT NOT NULL,
  points INTEGER NOT NULL,
  committed INTEGER NOT NULL DEFAULT 0,
  batch_id TEXT,
  collected_at TEXT NOT NULL,
  UNIQUE(walk_id, object_id)
);

CREATE TABLE IF NOT EXISTS commits (
  id TEXT PRIMARY KEY NOT NULL,
  walk_id TEXT NOT NULL REFERENCES walks(id) ON DELETE CASCADE,
  batch_id TEXT NOT NULL UNIQUE,
  commit_hash TEXT,
  points_awarded INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS action_executions (
  id TEXT PRIMARY KEY NOT NULL,
  walk_id TEXT NOT NULL REFERENCES walks(id) ON DELETE CASCADE,
  action_id TEXT NOT NULL,
  batch_id TEXT NOT NULL UNIQUE,
  status TEXT NOT NULL,
  error_message TEXT,
  commit_hash TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS settings (
  key TEXT PRIMARY KEY NOT NULL,
  value TEXT NOT NULL
);
