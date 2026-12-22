// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Routes and fields the server is still adding. Each is null (or says nothing) until it is switched on: replace its one
// line with the one in the comment above it, once client.generated.ts has it.
import type { Playback, Queue } from '../api/client.generated'
import type { Http } from '../api/http'

/** `url` is opened as it is. */
export type AlbumExtra = { name: string; kind: 'booklet' | 'text' | 'picture' | (string & {}); size: number; url: string }
type AlbumExtras = (http: Http, albumId: string) => Promise<{ files: AlbumExtra[] }>
// on: export const albumExtras: AlbumExtras | null = (http, albumId) => listAlbumExtras(http, albumId)
export const albumExtras = null as AlbumExtras | null

type StartStation = (http: Http, songId: string, version: number) => Promise<Queue>
// on: export const stationQueue: StartStation | null = (http, songId, version) => startStation(http, { songId }, { version })
export const stationQueue = null as StartStation | null

export type PlayedSource = { container?: string; size?: number; bitrate?: number; codecs?: string | string[] }
// on: export const sourceOf = (p: Playback): PlayedSource | undefined => p.source
export const sourceOf = (_p: Playback): PlayedSource | undefined => undefined
