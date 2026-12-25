// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Which of the files a person picked are sent, and what is left of .nfo files before they are. Nothing here touches the
// page or the network, so node tests load it. What a file holds is the server's to judge: this only spares sending
// what can't be it.

/** Where somebody comes from: the server's own words for it (api/client/bring.yaml, BringSource). */
export type From = 'sections' | 'items' | 'player' | 'list' | 'sidecars'

/** What is known of a picked file before it is read. */
export type Picked = { name: string; size: number }

/** The database files of each, by name. A copy the other server made itself has a date after it. */
const NAMES: Partial<Record<From, RegExp>> = {
  sections: /^com\.plexapp\.plugins\.library\.db(-\d{4}-\d\d-\d\d)?$/i,
  items: /^(library|jellyfin)\.db$/i,
  player: /^MyVideos\d+\.db$/i,
}

/** Written beside a database while its server runs, or after it was stopped hard: what is in there isn't in the copy. */
const unfinished = (files: Picked[], name: string) => files.some((f) => f.name.toLowerCase() === name.toLowerCase() + '-wal' && f.size > 0)

export type Chosen<F> = { send: F[]; problem?: 'none' | 'running' }

/**
 * The files to send of those picked, one by one or as a whole folder. A single file is always sent, whatever it is
 * called: people rename copies.
 */
export function choose<F extends Picked>(from: From, files: F[]): Chosen<F> {
  const pattern = NAMES[from]
  if (!pattern || files.length === 1) return files.length ? { send: files.slice(0, 1) } : { send: [], problem: 'none' }
  let send = files.filter((f) => pattern.test(f.name) && f.size > 0)
  // Of several versions the newest is the one in use, and of a server's own copies the file itself.
  if (from === 'player') send = send.sort((a, b) => Number(b.name.replace(/\D/g, '')) - Number(a.name.replace(/\D/g, ''))).slice(0, 1)
  if (from === 'sections') send = send.sort((a, b) => a.name.length - b.name.length || b.name.localeCompare(a.name)).slice(0, 1)
  if (!send.length) return { send, problem: 'none' }
  return send.some((f) => unfinished(files, f.name)) ? { send, problem: 'running' } : { send }
}

/** The most text sent of a folder's .nfo files: a little under what the server takes. */
export const MOST_NFO_TEXT = 30 * 1024 * 1024
/** An .nfo larger than this isn't one. */
export const MOST_NFO = 1024 * 1024

/** Whether an .nfo says anything about somebody: most only describe the title. */
const personal = /<(watched|playcount|userrating|resume|set)\b/i
/** What takes the most room and says nothing about what was watched. */
const bulky = /<(plot|outline|actor|thumb|fanart|fileinfo|review|tagline|art)\b[^>]*>[\s\S]*?<\/\1>/gi

/** What is sent of an .nfo file, or nothing when it doesn't say what somebody did. */
export function trimmed(text: string): string | undefined {
  return personal.test(text) ? text.replace(bulky, '') : undefined
}

/** The end of a file's path, its folder and its name: enough to know it here, and no more is sent. */
export const pathEnd = (path: string) => path.split('/').slice(-2).join('/')

/** The account whose name is a person's there, so that most people find it chosen already. */
export function sameName(name: string | undefined, accounts: { id: string; name: string; displayName?: string }[]): string {
  const wanted = name?.trim().toLowerCase()
  return (wanted && accounts.find((a) => a.name.toLowerCase() === wanted || a.displayName?.toLowerCase() === wanted)?.id) || ''
}
