-- Bookmarks in audiobooks and videos too. Their place is the time, in position_ms; an audiobook's also says the chapter.
ALTER TABLE bookmarks ADD COLUMN track INTEGER;
