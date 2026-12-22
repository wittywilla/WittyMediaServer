-- Which module's scan hook identified an item (NULL: the library itself, or a provider), and the play route a
-- module set on it (NULL: played by the server). A module may set a play route on items it identified.
ALTER TABLE items ADD COLUMN identified_by TEXT;
ALTER TABLE items ADD COLUMN play_route TEXT;
CREATE INDEX items_identified_by ON items(identified_by) WHERE identified_by IS NOT NULL;
