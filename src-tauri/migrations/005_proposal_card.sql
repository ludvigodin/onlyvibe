-- Structured recommendation cards: why / likely_paths / effort on proposals.
ALTER TABLE code_proposals ADD COLUMN why TEXT NOT NULL DEFAULT '';
ALTER TABLE code_proposals ADD COLUMN likely_paths_json TEXT NOT NULL DEFAULT '[]';
ALTER TABLE code_proposals ADD COLUMN effort TEXT NOT NULL DEFAULT '';
