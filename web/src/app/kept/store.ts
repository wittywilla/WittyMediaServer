// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Where what is kept on this device lies: each film a file of its own in the browser's private file system (it is read
// in parts, never whole), what is known of it in a database, and its pictures and words apart, as those are only read
// to be shown. Every tab hears of a change.
import type { Kept } from './model.ts'

export type Words = { language?: string; title?: string; forced: boolean; sdh: boolean; commentary: boolean; default: boolean; text: string }
/** What goes with a film: its pictures, its subtitles as WebVTT, its chapters. */
export type Extras = { poster?: Blob; wide?: Blob; words: Words[]; chapters: { start: number; name: string }[] }

const FOLDER = 'kept'
let opened: Promise<IDBDatabase> | null = null
function open(): Promise<IDBDatabase> {
  return (opened ??= new Promise<IDBDatabase>((done, fail) => {
    const ask = indexedDB.open('wms-kept', 1)
    ask.onupgradeneeded = () => { ask.result.createObjectStore('kept', { keyPath: 'key' }); ask.result.createObjectStore('extras'); ask.result.createObjectStore('about') }
    ask.onsuccess = () => { ask.result.onclose = () => { opened = null }; done(ask.result) }
    ask.onerror = () => { opened = null; fail(ask.error) }
  }))
}
async function run<T>(store: 'kept' | 'extras' | 'about', mode: IDBTransactionMode, work: (s: IDBObjectStore) => IDBRequest<T>): Promise<T> {
  const db = await open()
  return new Promise<T>((done, fail) => {
    const tx = db.transaction(store, mode)
    const ask = work(tx.objectStore(store))
    tx.oncomplete = () => done(ask.result)
    tx.onerror = tx.onabort = () => fail(tx.error ?? ask.error)
  })
}

// ---------------------------------------------------------------- telling

const heard = new Set<() => void>()
const others = typeof BroadcastChannel === 'function' ? new BroadcastChannel('wms-kept') : null
if (others) others.onmessage = () => heard.forEach((f) => f())
const tell = () => { heard.forEach((f) => f()); others?.postMessage(0) }
export const onKept = (f: () => void) => { heard.add(f); return () => { heard.delete(f) } }

// ---------------------------------------------------------------- what is known

export const listKept = async (account?: string): Promise<Kept[]> =>
  (await run<Kept[]>('kept', 'readonly', (s) => s.getAll())).filter((k) => account === undefined || k.account === account).sort((a, b) => b.addedAt - a.addedAt)
export const getKept = (key: string) => run<Kept | undefined>('kept', 'readonly', (s) => s.get(key))
export async function putKept(k: Kept) { await run('kept', 'readwrite', (s) => s.put(k)); tell() }

/** Changes one, in one step, so two tabs never undo each other's. Nothing happens when it is gone. */
export async function changeKept(key: string, patch: Partial<Kept>): Promise<Kept | undefined> {
  const db = await open()
  const now = await new Promise<Kept | undefined>((done, fail) => {
    const tx = db.transaction('kept', 'readwrite'), s = tx.objectStore('kept')
    let next: Kept | undefined
    const ask = s.get(key) as IDBRequest<Kept | undefined>
    ask.onsuccess = () => { if (ask.result) { next = { ...ask.result, ...patch }; s.put(next) } }
    tx.oncomplete = () => done(next)
    tx.onerror = tx.onabort = () => fail(tx.error)
  })
  tell()
  return now
}

export const getExtras = async (key: string): Promise<Extras> => (await run<Extras | undefined>('extras', 'readonly', (s) => s.get(key))) ?? { words: [], chapters: [] }
export const putExtras = async (key: string, e: Extras) => { await run('extras', 'readwrite', (s) => s.put(e, key)); tell() }

export const getAbout = <T,>(name: string) => run<T | undefined>('about', 'readonly', (s) => s.get(name))
export const putAbout = (name: string, value: unknown) => run('about', 'readwrite', (s) => s.put(value, name))

// ---------------------------------------------------------------- the files

export const fileName = (key: string) => key.replace(/[^\w-]/g, '_') + '.film'
const folder = async (create = false) => (await navigator.storage.getDirectory()).getDirectoryHandle(FOLDER, { create })
export const filmOf = async (key: string): Promise<File> => (await (await folder()).getFileHandle(fileName(key))).getFile()

/** Takes one away: first what is known of it, so whoever is fetching it stops, then its file. */
export async function dropKept(key: string) {
  await run('kept', 'readwrite', (s) => s.delete(key))
  await run('extras', 'readwrite', (s) => s.delete(key))
  await dropFile(key)
  tell()
}
/** A file still being written can't go yet: whoever writes it takes it away (keeper.ts), or the next sweep does. */
export async function dropFile(key: string) {
  try { await (await folder()).removeEntry(fileName(key)) } catch { /* not there, or being written */ }
}
/** Takes away files nothing is known of any more. */
export async function sweepFiles() {
  try {
    const here = await folder()
    const known = new Set((await listKept()).map((k) => fileName(k.key)))
    for await (const name of (here as unknown as { keys: () => AsyncIterable<string> }).keys()) if (!known.has(name)) await here.removeEntry(name).catch(() => {})
  } catch { /* nothing was ever kept */ }
}
