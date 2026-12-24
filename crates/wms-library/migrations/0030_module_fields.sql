-- What a module says of a title is kept under the module's name.
UPDATE items SET extra = json_set(extra, '$.fields', (
  SELECT json_group_object(CASE WHEN instr(f.key, '.') > 0 THEN f.key ELSE items.identified_by || '.' || f.key END,
    json(items.extra -> f.fullkey))
  FROM json_each(items.extra, '$.fields') f))
WHERE identified_by IS NOT NULL AND json_type(extra, '$.fields') = 'object'
  AND EXISTS (SELECT 1 FROM json_each(items.extra, '$.fields') f WHERE instr(f.key, '.') = 0);
