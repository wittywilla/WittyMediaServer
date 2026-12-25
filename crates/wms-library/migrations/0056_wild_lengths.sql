-- A length found in seconds was once kept as minutes. Titles whose files don't say how long they are lose a length
-- that may be such a one (from the source that gives units, or five hours and more) and are looked up again at the
-- next scan, after their disc was asked.
UPDATE items SET runtime_ms = NULL, describe = 1, extra = json_set(extra, '$.askLength', json('true'))
WHERE kind IN ('movie', 'episode', 'video') AND missing = 0 AND runtime_ms % 60000 = 0
  AND (runtime_ms >= 18000000 OR json_extract(ids, '$.wikidata') IS NOT NULL)
  AND NOT EXISTS (SELECT 1 FROM media_files m WHERE m.item_id = items.id AND m.probe IS NOT NULL);
