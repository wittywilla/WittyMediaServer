// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Package mediaextras finds and keeps the separated parts of a song for karaoke
// ("stems"), which go with a media file without being part of it.
//
// Everything here is plain functions over paths and bytes. It never decides who may see
// what: the server checks that before asking, and opens files beside media only through
// its own library checks. What an administrator uploads is kept in the server's own
// folder, never beside the media.
package mediaextras
