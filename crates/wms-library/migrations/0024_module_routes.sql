-- Which modules' scanDescribe was asked about an item (a JSON list of their ids), and which module set the route it
-- plays with. One that was only asked may set a route while there is none, and change only its own.
ALTER TABLE items ADD COLUMN described_by TEXT;
ALTER TABLE items ADD COLUMN route_by TEXT;
