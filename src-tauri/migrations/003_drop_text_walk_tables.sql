-- Walkvibe is coding-only: drop the tables that only text-collecting walks used
-- (collected text, the `.walkvibe/collections.jsonl` commit ledger and its execution journal).
-- Coding walks track source changes in code_applications / code_commit_batches instead.

DROP TABLE IF EXISTS action_executions;
DROP TABLE IF EXISTS commits;
DROP TABLE IF EXISTS collections;
