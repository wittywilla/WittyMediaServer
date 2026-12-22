-- What a creator's video said about itself where it came from, and what an administrator put on it by hand. From then
-- on (`edited`) a scan keeps the video's own details as they are.
ALTER TABLE creator_items ADD COLUMN source_url TEXT NOT NULL DEFAULT '';
ALTER TABLE creator_items ADD COLUMN orig_views INTEGER NOT NULL DEFAULT 0;
ALTER TABLE creator_items ADD COLUMN orig_likes INTEGER NOT NULL DEFAULT 0;
-- Free details, a JSON object of names and texts.
ALTER TABLE creator_items ADD COLUMN custom TEXT NOT NULL DEFAULT '{}';
ALTER TABLE creator_items ADD COLUMN edited INTEGER NOT NULL DEFAULT 0;
