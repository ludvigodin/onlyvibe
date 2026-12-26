-- Copies of accepted edits that are not committed yet, saved before the next idea may change the
-- same files, so that discarding a failed idea can return to them.
CREATE TABLE accepted_files (
  walk_id TEXT NOT NULL,
  path TEXT NOT NULL,
  bytes BLOB NOT NULL,
  PRIMARY KEY (walk_id, path)
);
