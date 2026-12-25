-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- A special feature made from a file (items.extra $.special) is only ever one of the title it was added to. When that
-- title goes, or the link to it does, its record goes too, so it never turns up as a title of its own. No file is
-- touched by this.
CREATE TRIGGER specials_go_with_their_title AFTER DELETE ON item_links
WHEN EXISTS (SELECT 1 FROM items WHERE id = OLD.item_id AND json_extract(extra, '$.special') IS NOT NULL)
BEGIN
  DELETE FROM items WHERE id = OLD.item_id;
END;
