// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What this browser keeps when someone presses "Remember this device": for each server its own device key and sign-in,
// encrypted with a key of the browser's that can't be taken out, in IndexedDB. Nothing is kept otherwise.

/** How a server looks, from its file. `called`: another name somebody gave it here. `used`: when it was last connected. */
export type Face = { name: string; called?: string; color?: string; picture?: string; used?: number }
export type Kept = Face & { id: string; addrs: string[]; seed: Uint8Array; token: string }
type Stored = Face & { id: string; addrs: string[]; iv: Uint8Array<ArrayBuffer>; sealed: ArrayBuffer }

const DB = 'witty-connect'

const ask = <T>(r: IDBRequest<T>) => new Promise<T>((done, failed) => { r.onsuccess = () => done(r.result); r.onerror = () => failed(r.error) })

function open(): Promise<IDBDatabase> {
  const r = indexedDB.open(DB, 1)
  r.onupgradeneeded = () => { r.result.createObjectStore('keys'); r.result.createObjectStore('servers', { keyPath: 'id' }) }
  return ask(r)
}

async function store(name: 'keys' | 'servers', mode: IDBTransactionMode) { return (await open()).transaction(name, mode).objectStore(name) }

async function sealingKey(): Promise<CryptoKey> {
  const had = await ask<CryptoKey | undefined>((await store('keys', 'readonly')).get('seal'))
  if (had) return had
  const made = await crypto.subtle.generateKey({ name: 'AES-GCM', length: 256 }, false, ['encrypt', 'decrypt'])
  await ask((await store('keys', 'readwrite')).put(made, 'seal'))
  return made
}

export async function keep(k: Kept): Promise<void> {
  const iv = crypto.getRandomValues(new Uint8Array(12))
  const plain = new TextEncoder().encode(JSON.stringify({ seed: [...k.seed], token: k.token }))
  const sealed = await crypto.subtle.encrypt({ name: 'AES-GCM', iv }, await sealingKey(), plain)
  const { seed: _, token: __, ...open } = k
  const row: Stored = { ...open, iv, sealed }
  await ask((await store('servers', 'readwrite')).put(row))
}

export async function remembered(): Promise<Kept[]> {
  const rows = await ask<Stored[]>((await store('servers', 'readonly')).getAll())
  if (!rows.length) return []
  const key = await sealingKey()
  const out: Kept[] = []
  for (const r of rows) {
    try {
      const plain = JSON.parse(new TextDecoder().decode(await crypto.subtle.decrypt({ name: 'AES-GCM', iv: r.iv }, key, r.sealed))) as { seed: number[]; token: string }
      const { iv: _, sealed: __, ...open } = r
      out.push({ ...open, seed: new Uint8Array(plain.seed), token: plain.token })
    } catch { /* sealed by a key that is gone: it can't be opened again */ }
  }
  return out.sort((a, b) => (b.used ?? 0) - (a.used ?? 0))
}

export const forget = async (id: string): Promise<void> => { await ask((await store('servers', 'readwrite')).delete(id)) }

/** Everything this page has put in this browser, gone. */
export async function forgetEverything(): Promise<void> {
  localStorage.clear()
  sessionStorage.clear()
  for (const name of await caches.keys()) await caches.delete(name)
  for (const r of await navigator.serviceWorker.getRegistrations()) await r.unregister()
  await new Promise<void>((done) => { const r = indexedDB.deleteDatabase(DB); r.onsuccess = r.onerror = r.onblocked = () => done() })
}
