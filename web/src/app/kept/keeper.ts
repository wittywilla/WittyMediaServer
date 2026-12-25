// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Keeps titles on this device: asks the server for the copy (keepOffline), waits while it is made, has it written here
// (writer.ts), renews what is here (renewOffline) and tells the server where someone got to without it. One tab does the
// fetching at a time; another takes over when it is closed. Nothing here draws anything.
import { useEffect, useState } from 'react'
import { t } from '../../i18n'
import { toast } from '../../ui/Toast'
import { getItem, getPicture, getPlaybackSubtitles, keepOffline, renewOffline, saveProgress, startPlayback, stopPlayback, type Item, type OfflineCopy, type OfflineSize } from '../api/client.generated'
import { Failed, type Http } from '../api/http'
import { thisDevice } from '../player/device'
import { keptFor, NOBODY, setKeptBefore, setKeptFor } from './flag'
import { beganAgain, honestNow, keyOf, placeToSend, type Kept, type KeptFault } from './model.ts'
import { changeKept, dropFile, dropKept, getAbout, getKept, listKept, onKept, putAbout, putExtras, putKept, sweepFiles, fileName, type Extras, type Words } from './store.ts'
import type { Order, Told } from './writer.ts'

type Me = { http: Http; account: string }
let me: Me | null = null
const iAm = (http: Http, account: string) => { if (me?.account !== account || me.http !== http) me = { http, account } }

const HOUR = 3600e3
const busy = (k: Kept) => k.state === 'waiting' || k.state === 'making' || k.state === 'getting'
const lost = (e: unknown) => e instanceof Failed && (e.status === 0 || e.status >= 500 || e.status === 401 || e.status === 429)
/** Waits, or less when the network comes back. */
const rest = (ms: number) => new Promise<void>((done) => {
  const end = () => { window.clearTimeout(timer); window.removeEventListener('online', end); done() }
  const timer = window.setTimeout(end, ms)
  window.addEventListener('online', end)
})

/** Someone is signed in and this browser has kept something before: looks after what is here, and goes on fetching. */
export async function startKeeping(http: Http, account: string) {
  iAm(http, account)
  await sweepFiles()
  await count(account)
  await lookAfter()
  void fetchAll()
}
/** Signed out, or someone else: nothing more is fetched for them. */
export function stopKeeping() { me = null; current?.post('stop') }
if (typeof window !== 'undefined') window.addEventListener(NOBODY, stopKeeping)

/** Whether there is anything to show with no network, for the next start of the app (flag.ts). */
async function count(account: string) {
  setKeptFor({ account, any: (await listKept(account)).some((k) => k.state === 'ready') })
}

// ---------------------------------------------------------------- renewing

/** The time now, by a clock that can't be set back to make a copy last. */
export const timeHere = async () => honestNow(Date.now(), (await getAbout<number>('seen')) ?? 0)

/**
 * Renews the copies here and takes away what this account may not keep any more; then the places people got to, both
 * ways. Once an hour at most, unless `now`. Without the server nothing changes.
 */
export async function lookAfter(now = false) {
  const who = me
  if (!who) return
  const mark = 'looked:' + who.account
  const all = await listKept(who.account)
  if (!all.length || (!now && Date.now() - ((await getAbout<number>(mark)) ?? 0) < HOUR && !all.some((k) => k.unsent))) return
  try {
    const { items } = await renewOffline(who.http, { items: all.slice(0, 500).map((k) => k.item) })
    // The server was reached just now, so a clock that had run ahead is right again.
    await putAbout('seen', Date.now())
    for (const r of items) {
      const k = all.find((x) => x.item === r.itemId)
      if (!k) continue
      if (r.revoked) {
        await dropKept(k.key)
        toast(t('“{title}” isn’t available to you any more, so it was removed from this device.', { title: k.title }), { tone: 'warn' })
      } else if (k.state === 'ready') await changeKept(k.key, { endsAt: r.licenceEndsAt })
    }
    await count(who.account)
    for (const k of await listKept(who.account)) if (k.state === 'ready') await samePlace(who, k)
    await putAbout(mark, Date.now())
  } catch { /* the server can't be reached: next time */ }
}

async function samePlace({ http }: Me, k: Kept) {
  const server = (await getItem(http, k.item)).progress
  const send = placeToSend(k, server)
  if (send) await saveProgress(http, k.item, send)
  const place = send ?? server
  await changeKept(k.key, { unsent: false, positionMs: place?.positionMs ?? 0, knownMs: place?.positionMs ?? 0, watched: place?.watched })
}
/** After watching a copy here: its place, told at once where the server can be reached. */
export async function tellPlace(key: string) {
  const k = await getKept(key)
  if (me && k?.unsent && k.account === me.account) await samePlace(me, k).catch(() => {})
}
export const keepPlace = (key: string, positionMs: number, watched: boolean) => changeKept(key, { positionMs, unsent: true, ...(watched ? { watched } : {}) })

// ---------------------------------------------------------------- choosing

/** Whether this browser plays the file as it is: the server judges it from what the browser says it plays. */
export async function playsAsItIs(http: Http, item: string): Promise<boolean> {
  const p = await startPlayback(http, item, { device: thisDevice(), quality: 'original', positionMs: 0 })
  if (p.id) void stopPlayback(http, p.id).catch(() => {})
  return p.method === 'direct'
}

export async function keep(http: Http, account: string, title: { item: Item; show?: Item; season?: Item }, size: OfflineSize) {
  iAm(http, account)
  setKeptBefore()
  const { item, show, season } = title
  // Asked of the person by some browsers, granted quietly by others: then the browser doesn't clear it by itself.
  void navigator.storage.persist?.().catch(() => false)
  const at = item.kind === 'episode' ? [season?.index !== undefined ? 'S' + season.index : '', item.index !== undefined ? 'E' + item.index : ''].filter(Boolean).join(' ') : ''
  await putKept({
    key: keyOf(account, item.id), account, item: item.id, kind: item.kind, title: item.title, ...(show ? { show: show.title } : {}), ...(at ? { at, season: season?.index, number: item.index } : {}),
    year: item.year, runtimeMs: item.runtimeMs, quality: size.quality, label: size.label, bytes: size.bytes, sure: size.ready, got: 0, state: 'waiting',
    addedAt: Date.now(), positionMs: item.progress?.positionMs ?? 0, knownMs: item.progress?.positionMs ?? 0, watched: item.progress?.watched,
  })
  if (keptFor()?.account !== account) await count(account)
  // Before the film: with the network gone, the app itself has to be here too.
  void import('../offlinePage').then((m) => m.keepOfflinePage(true)).catch(() => {})
  void fetchAll()
}
export const pause = (key: string) => changeKept(key, { state: 'paused', stalled: false })
export async function goOnWith(key: string) {
  await changeKept(key, { state: 'waiting', stalled: false, fault: undefined, said: undefined })
  void fetchAll()
}
export async function remove(key: string) {
  const k = await getKept(key)
  await dropKept(key)
  if (k && me?.account === k.account) await count(k.account)
}

// ---------------------------------------------------------------- fetching

let fetching = false
async function fetchAll() {
  if (fetching) return
  fetching = true
  try { await navigator.locks.request('wms-kept', async () => { while (await fetchNext()) { /* the next one */ } }) } catch { /* the page is going away */ } finally { fetching = false }
  // One added while the last was being finished.
  if (me && (await listKept(me.account)).some(busy)) void fetchAll()
}

async function fetchNext(): Promise<boolean> {
  const who = me
  if (!who) return false
  const next = (await listKept(who.account)).filter(busy).pop()
  if (!next) return false
  await fetchOne(who, next.key)
  return true
}

const fail = (key: string, fault: KeptFault, said?: string) => changeKept(key, { state: 'failed', stalled: false, fault, said })

async function fetchOne(who: Me, key: string) {
  let was: { making: boolean; progress?: number } = { making: false }
  let anew = 0, lostFile = 0
  let more: Promise<unknown> | null = null
  for (;;) {
    const k = await getKept(key)
    if (!k || !busy(k) || me !== who) return
    more ??= gather(who, k)
    let copy: OfflineCopy
    try { copy = await keepOffline(who.http, k.item, { quality: k.quality }) } catch (e) {
      if (!lost(e)) { await fail(key, 'said', e instanceof Failed ? e.message : undefined); return }
      await changeKept(key, { stalled: true })
      await rest(15e3)
      continue
    }
    if (copy.state !== 'ready' || !copy.url || copy.bytes === undefined) {
      const now = { making: copy.state === 'making', progress: copy.progress }
      // Asking is the only way to see how it goes, and asking for one that failed starts it again: the second time is enough.
      if (beganAgain(was, now) && ++anew > 1) { await fail(key, 'made'); return }
      was = now
      const still = await getKept(key)
      if (!still || !busy(still)) return
      await changeKept(key, { state: now.making ? 'making' : 'waiting', progress: copy.progress, position: copy.position, stalled: false })
      await rest(now.making ? 3000 : 6000)
      continue
    }
    const still = await getKept(key)
    if (!still || !busy(still)) return
    await changeKept(key, { state: 'getting', url: copy.url, bytes: copy.bytes, sure: true, endsAt: copy.licenceEndsAt, stalled: false, progress: undefined, position: undefined })
    const said = await write({ url: copy.url, folder: 'kept', name: fileName(key), bytes: copy.bytes }, key)
    if (said.kind === 'done') {
      await more
      if (!await changeKept(key, { state: 'ready', got: said.total, bytes: said.total, stalled: false })) { await dropFile(key); return }
      await putAbout('seen', await timeHere())
      await count(who.account)
      toast(t('“{title}” is on this device now', { title: k.title }), { tone: 'ok' })
      return
    }
    if (said.kind === 'stopped') { if (!await getKept(key)) await dropFile(key); return }
    if (said.why === 'full' || said.why === 'unsupported') {
      await dropFile(key)
      await changeKept(key, { got: 0 })
      await fail(key, said.why)
      return
    }
    // The server took the copy away meanwhile (404), or made another: it is asked for again, a few times at most.
    if (said.why === 'changed' || said.status === 404) { if (++lostFile > 3) { await fail(key, 'gone'); return } await rest(1000); continue }
    if (said.why === 'refused' && said.status !== 401 && said.status !== 429) { await fail(key, 'said', said.said); return }
    await changeKept(key, { stalled: true })
    await rest(10e3)
  }
}

type Ended = Exclude<Told, { kind: 'got' }>
let current: { post: (m: 'stop') => void } | null = null
function write(order: Order, key: string): Promise<Ended> {
  return new Promise((done) => {
    const worker = new Worker(new URL('./writer.ts', import.meta.url), { type: 'module' })
    current = { post: (m) => worker.postMessage(m) }
    const off = onKept(() => void getKept(key).then((k) => { if (k?.state !== 'getting') worker.postMessage('stop') }, () => {}))
    const end = (m: Ended) => { off(); current = null; worker.terminate(); done(m) }
    worker.onerror = () => end({ kind: 'failed', why: 'unsupported' })
    worker.onmessage = (e: MessageEvent<Told>) => {
      if (e.data.kind === 'got') void changeKept(key, { got: e.data.got, bytes: e.data.total, stalled: false }).catch(() => {})
      else end(e.data)
    }
    worker.postMessage(order)
  })
}

// ---------------------------------------------------------------- what goes with it

const text = async (http: Http, url: string): Promise<string> => {
  const [, id, file] = /\/playbacks\/([^/]+)\/subtitles\/([^/?]+)/.exec(url) ?? []
  // The address as the server wrote it: what it carries after the name goes along.
  const answer = id ? await getPlaybackSubtitles(http, decodeURIComponent(id), decodeURIComponent(file), Object.fromEntries(new URLSearchParams(url.split('?')[1]))) : await fetch(url, { credentials: 'same-origin' })
  if (!answer.ok) throw new Error('no words')
  return answer.text()
}

/** The pictures, subtitles and chapters of a title. What can't be had is left out: the film plays without it. */
async function gather({ http }: Me, k: Kept) {
  const out: Extras = { words: [], chapters: [] }
  try {
    const { pictures } = await getItem(http, k.item)
    const picture = (id: string | undefined, w: number) => (id ? getPicture(http, id, { w }, { headers: { Accept: 'image/*' } }).then((r) => r.blob()).catch(() => undefined) : undefined)
    ;[out.poster, out.wide] = await Promise.all([picture(pictures?.poster, 360), picture(pictures?.backdrop, 1280)])
    await putExtras(k.key, out)
    const p = await startPlayback(http, k.item, { device: thisDevice(), positionMs: 0 })
    out.chapters = p.chapters.map((c) => ({ start: c.startMs / 1000, name: c.title ?? '' }))
    const tracks = p.subtitleTracks.filter((s) => s.url)
    const got: (Words | null)[] = []
    // A few at a time: the server takes each out of the film's file.
    for (let i = 0; i < tracks.length; i += 3) {
      got.push(...await Promise.all(tracks.slice(i, i + 3).map((s) => text(http, s.url!).then(
        (words): Words => ({ language: s.language, title: s.title, forced: s.forced, sdh: s.sdh, commentary: s.commentary, default: s.default, text: words }), () => null))))
    }
    out.words = got.filter((w) => w !== null)
    if (p.id) void stopPlayback(http, p.id).catch(() => {})
  } catch { /* what there is */ }
  if (await getKept(k.key)) await putExtras(k.key, out).catch(() => {})
}

// ---------------------------------------------------------------- for what draws it

/** What this account keeps here, as it changes; null until it is read. */
export function useKept(account: string | undefined): Kept[] | null {
  const [all, setAll] = useState<Kept[] | null>(null)
  useEffect(() => {
    if (!account) return
    let on = true
    const read = () => void listKept(account).then((l) => { if (on) setAll(l) }, () => { if (on) setAll([]) })
    read()
    const off = onKept(read)
    return () => { on = false; off() }
  }, [account])
  return all
}
