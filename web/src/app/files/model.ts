// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// How paths and names of the server's computer are read, for every screen that shows its folders. No page and no
// language here, so that it is tested on its own.

/** What separates a path's parts, told from the path alone: a whole path starts with it, or with a Windows drive. A name
    on Linux or a Mac may have a \ in it. */
export const sepOf = (path: string) => (path.startsWith('/') ? '/' : path.includes('\\') ? '\\' : '/')

/** The names from the top down to `path`, each with its own whole path. */
export const crumbs = (path: string, sep: string): { name: string; path: string }[] => {
  const top = path.startsWith(sep + sep) ? sep + sep : path.startsWith(sep) ? sep : ''
  const parts = path.slice(top.length).split(sep).filter(Boolean)
  // Another computer has no folder of its own to open: its first is the share.
  if (top === '\\\\' && parts.length > 1) parts.splice(0, 2, parts[0] + sep + parts[1])
  const out = top === sep ? [{ name: sep, path: sep }] : []
  let so = top
  parts.forEach((name, i) => {
    so += (i ? sep : '') + name
    out.push({ name, path: /^[A-Za-z]:$/.test(so) ? so + sep : so })
  })
  return out
}

/** The last name of a path, or the whole of one that has none, such as "/". */
export const lastName = (path: string) => crumbs(path, sepOf(path)).at(-1)?.name ?? path

export type Kind = 'folder' | 'video' | 'audio' | 'picture' | 'book' | 'disc' | 'subtitles' | 'file'
const ENDINGS: Partial<Record<Kind, string>> = {
  video: 'mkv mp4 m4v avi mov wmv ts m2ts webm mpg mpeg vob flv',
  audio: 'mp3 flac m4a m4b aac ogg opus wav wma aiff ape dsf',
  picture: 'jpg jpeg png gif webp heic heif avif tif tiff bmp raw dng',
  book: 'epub pdf cbz cbr cb7 cbt mobi azw3 djvu',
  disc: 'iso img cue',
  subtitles: 'srt ass ssa vtt sub idx sup',
}
const KIND_OF = new Map(Object.entries(ENDINGS).flatMap(([kind, all]) => all.split(' ').map((e) => [e, kind as Kind])))

/** What a file is, by its ending. A name without a dot has none, whatever it is called. */
export const kindOf = (e: { name: string; dir: boolean }): Kind => {
  if (e.dir) return 'folder'
  const dot = e.name.lastIndexOf('.')
  return (dot >= 0 && KIND_OF.get(e.name.slice(dot + 1).toLowerCase())) || 'file'
}

// One for all: making one for each comparison takes seconds in a folder of thousands.
const names = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' })

/** By name as people count: "Part 2" before "Part 10". */
export const byName = (a: { name: string }, b: { name: string }) => names.compare(a.name, b.name)

/** Whether a name has the words looked for in it. A Mac writes é as e and a mark, where a keyboard gives one letter. */
export const matches = (name: string, find: string) => plain(name).includes(plain(find.trim()))
const plain = (text: string) => text.normalize('NFC').toLocaleLowerCase()

/** A name as it is shown. Characters that turn the direction of text make a name read as another one ("gpj.exe" as
    "exe.jpg"), and control characters can hide a part of it: each is shown as a mark. What is copied or opened stays as it is. */
export const asShown = (name: string) => name.replace(/[\u0000-\u001f\u007f-\u009f\u2028-\u202e\u2066-\u2069]/g, '\ufffd')
