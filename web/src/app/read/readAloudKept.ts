// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A recording stays on this device until the server has taken its sound.
import type { Turn } from './readAloudModel'

export type Waiting = { item: string; id: string; sound: Blob; turns: Turn[] }

function db(): Promise<IDBDatabase> {
  return new Promise((done, fail) => {
    const open = indexedDB.open('wms-read-aloud', 1)
    open.onupgradeneeded = () => { open.result.createObjectStore('waiting', { keyPath: 'id' }) }
    open.onsuccess = () => done(open.result)
    open.onerror = () => fail(open.error)
  })
}

async function run<T>(mode: IDBTransactionMode, ask: (s: IDBObjectStore) => IDBRequest<T>): Promise<T> {
  const open = await db()
  try {
    return await new Promise<T>((done, fail) => {
      const tx = open.transaction('waiting', mode)
      const req = ask(tx.objectStore('waiting'))
      tx.oncomplete = () => done(req.result)
      tx.onerror = tx.onabort = () => fail(tx.error)
    })
  } finally { open.close() }
}

export const keepRecording = (w: Waiting) => run('readwrite', (s) => s.put(w))
export const dropRecording = (id: string) => run('readwrite', (s) => s.delete(id))
export const waitingFor = (item: string) => run<Waiting[]>('readonly', (s) => s.getAll() as IDBRequest<Waiting[]>).then((all) => all.filter((w) => w.item === item))
