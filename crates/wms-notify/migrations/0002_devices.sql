-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors
-- One notification, one id, on all of a person's devices. Times are Unix seconds.

-- read_at: 0 unread, a time when read, -1 cleared, -2 put off until later_at.
-- version: the person's version when it last changed. joins: later ones with the same word are joined to it while it is
-- unread. from_session: the sign-in it came from, which isn't told aloud.
ALTER TABLE notifications ADD COLUMN version INTEGER NOT NULL DEFAULT 1;
ALTER TABLE notifications ADD COLUMN joins TEXT NOT NULL DEFAULT '';
ALTER TABLE notifications ADD COLUMN count INTEGER NOT NULL DEFAULT 1;
ALTER TABLE notifications ADD COLUMN item_id INTEGER NOT NULL DEFAULT 0;
ALTER TABLE notifications ADD COLUMN urgent INTEGER NOT NULL DEFAULT 0;
ALTER TABLE notifications ADD COLUMN expires_at INTEGER NOT NULL DEFAULT 0;
ALTER TABLE notifications ADD COLUMN later_at INTEGER NOT NULL DEFAULT 0;
ALTER TABLE notifications ADD COLUMN from_session INTEGER NOT NULL DEFAULT 0;
CREATE INDEX notifications_version ON notifications (account_id, version);
CREATE INDEX notifications_later ON notifications (later_at) WHERE read_at = -2;

-- version: rises with every change in the person's notifications. forgotten: the highest version of one that was let
-- go for good, so a device that knows less asks for everything.
CREATE TABLE notify_people (
  account_id  INTEGER PRIMARY KEY REFERENCES accounts (id) ON DELETE CASCADE,
  version     INTEGER NOT NULL DEFAULT 0,
  forgotten   INTEGER NOT NULL DEFAULT 0,
  quiet       TEXT NOT NULL DEFAULT '',
  lock_screen TEXT NOT NULL DEFAULT 'all'
) STRICT;
INSERT INTO notify_people (account_id, version) SELECT DISTINCT account_id, 1 FROM notifications;

-- How one sign-in's device gets them. It goes with the sign-in.
CREATE TABLE notify_devices (
  session_id  INTEGER PRIMARY KEY REFERENCES sessions (id) ON DELETE CASCADE,
  device_on   INTEGER NOT NULL DEFAULT 1,
  permission  TEXT NOT NULL DEFAULT 'notAsked',
  muted       TEXT NOT NULL DEFAULT '[]',
  languages   TEXT NOT NULL DEFAULT '',
  push_kind   TEXT NOT NULL DEFAULT '',
  endpoint    TEXT NOT NULL DEFAULT '',
  p256dh      TEXT NOT NULL DEFAULT '',
  auth        TEXT NOT NULL DEFAULT ''
) STRICT;
