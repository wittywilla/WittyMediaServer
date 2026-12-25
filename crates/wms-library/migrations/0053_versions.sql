-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- The copies of one title share one place and one watched mark, kept on the main title. These move whatever is kept
-- under a copy, whoever wrote it, to the main one. Where both have a row, the later one stays.

-- When a copy is joined to a title, or moved to another one.
CREATE TRIGGER versions_joined AFTER INSERT ON item_links WHEN NEW.link = 'version' BEGIN
  INSERT INTO progress (account_id, item_id, position_ms, runtime_ms, watched, play_count, updated_at, put_off)
    SELECT account_id, NEW.main_id, position_ms, runtime_ms, watched, play_count, updated_at, put_off
      FROM progress WHERE item_id = NEW.item_id
    ON CONFLICT (account_id, item_id) DO UPDATE SET position_ms = excluded.position_ms,
      runtime_ms = excluded.runtime_ms, watched = excluded.watched,
      play_count = max(play_count, excluded.play_count), updated_at = excluded.updated_at, put_off = excluded.put_off
      WHERE excluded.updated_at > progress.updated_at;
  DELETE FROM progress WHERE item_id = NEW.item_id;
END;

CREATE TRIGGER versions_moved AFTER UPDATE ON item_links WHEN NEW.link = 'version' BEGIN
  INSERT INTO progress (account_id, item_id, position_ms, runtime_ms, watched, play_count, updated_at, put_off)
    SELECT account_id, NEW.main_id, position_ms, runtime_ms, watched, play_count, updated_at, put_off
      FROM progress WHERE item_id = NEW.item_id
    ON CONFLICT (account_id, item_id) DO UPDATE SET position_ms = excluded.position_ms,
      runtime_ms = excluded.runtime_ms, watched = excluded.watched,
      play_count = max(play_count, excluded.play_count), updated_at = excluded.updated_at, put_off = excluded.put_off
      WHERE excluded.updated_at > progress.updated_at;
  DELETE FROM progress WHERE item_id = NEW.item_id;
END;

-- When something else (an import, a module) writes under a copy.
CREATE TRIGGER versions_progress AFTER INSERT ON progress
WHEN EXISTS (SELECT 1 FROM item_links WHERE item_id = NEW.item_id AND link = 'version') BEGIN
  INSERT INTO progress (account_id, item_id, position_ms, runtime_ms, watched, play_count, updated_at, put_off)
    SELECT NEW.account_id, main_id, NEW.position_ms, NEW.runtime_ms, NEW.watched, NEW.play_count, NEW.updated_at,
        NEW.put_off
      FROM item_links WHERE item_id = NEW.item_id
    ON CONFLICT (account_id, item_id) DO UPDATE SET position_ms = excluded.position_ms,
      runtime_ms = excluded.runtime_ms, watched = excluded.watched,
      play_count = max(play_count, excluded.play_count), updated_at = excluded.updated_at, put_off = excluded.put_off
      WHERE excluded.updated_at > progress.updated_at;
  DELETE FROM progress WHERE account_id = NEW.account_id AND item_id = NEW.item_id;
END;

-- What was joined before this.
UPDATE item_links SET link = link WHERE link = 'version';
