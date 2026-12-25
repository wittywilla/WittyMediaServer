// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// The app's end of the view bridge (module API 7): the messages a module's view sends over its MessagePort, checked
// against the SDK's schemas/7/view-bridge.json, and handed to the handlers the frame (ViewFrame.tsx) gives. Nothing
// here knows React, the server or the page, so the tests give it handlers of their own.
//
// The handshake: the host posts {witty: 7} to the frame with a MessagePort, and the view asks `hello` on it. A message
// whose envelope is wrong (not JSON-RPC 2.0, no whole-number id) is dropped, as the schema says. A request with a good id
// is always answered, so the view's promise never waits for ever: a method it doesn't know, or params that don't fit,
// get a failure with the problem in `data`.

import type { ModuleViews, ViewList, ViewOperation } from '../api/client.generated'
import { actionsOf, type Action } from '../modules/controls.ts'

export const BRIDGE_VERSION = 7

// ---------------------------------------------------------------- limits (the SDK's)

export const LIMITS = {
  /** What opened the view, given to it as hello's params. */
  openParams: 16 * 1024,
  /** What navigate and cast give a view. */
  viewParams: 4096,
  storageKey: 128,
  storageValue: 64 * 1024,
  closeResult: 64 * 1024,
  settings: 64 * 1024,
  save: 64 * 1024 * 1024,
  saveName: 120,
  saveType: 100,
  notify: 200,
  item: 200,
  /** How many pictures one images request asks for, and how many are signed at once. */
  images: 200,
  imagesAtOnce: 8,
  page: 200,
  stream: 2048,
  height: 20000,
  width: 4096,
  pickQuery: 100,
  /** How long a view has to answer back or control. */
  askMs: 1000,
  /** How long it has to answer control with stop, as it may be saving. */
  stopMs: 15000,
  /** A view's words above the password field. */
  confirm: 200,
} as const

/** The codes a failure carries, from the SDK's errors.md. */
export const CODES = {
  /** The request doesn't match the contract: params that don't fit the bridge's schema, or are too big. */
  misfit: 'WM3002',
  /** A file to save is more than 64 MB. */
  tooBig: 'WM5011',
  /** A reader call, from a view the app didn't open as a reader. */
  notReader: 'WM4015',
  /** A book whose format the view's reader entry doesn't list. */
  wrongFormat: 'WM4019',
  /** The view's storage is full (the server says it). */
  storageFull: 'WM4021',
  /** No motion clip (the server says it). */
  noMotion: 'WM4008',
  /** Something the bridge has but this app can't do yet. No WM code says this. */
  notYet: 'not_supported',
} as const

// ---------------------------------------------------------------- message shapes

export const METHODS = [
  'hello', 'call', 'navigate', 'play', 'cast', 'notify', 'theme', 'resize', 'image', 'pickImage', 'close', 'save', 'socket', 'media',
  'storage.get', 'storage.set', 'storage.remove', 'storage.keys', 'settings.get', 'settings.save', 'key', 'images', 'controls',
  'reader.info', 'reader.page', 'reader.file', 'reader.chapter', 'reader.search', 'reader.progress', 'reader.report',
] as const
export type Method = (typeof METHODS)[number]
export const NOTIFICATIONS = ['theme.changed', 'visibility', 'settings', 'message'] as const
export type NotificationMethod = (typeof NOTIFICATIONS)[number]
export type HostAsk = 'back' | 'control'

/** The problem a failure carries: the module's or server's as it came, or the app's own. */
export type Problem = { status: number; code: string; title: string; detail?: string; fix?: string; type?: string }
export type Request = { jsonrpc: '2.0'; id: number; method: string; params?: Record<string, unknown> }
export type Success = { jsonrpc: '2.0'; id: number; result: unknown }
export type Failure = { jsonrpc: '2.0'; id: number; error: { code: number; message: string; data?: Problem } }
export type Notification = { jsonrpc: '2.0'; method: NotificationMethod; params?: Record<string, unknown> }
export type HostRequest = { jsonrpc: '2.0'; id: number; method: HostAsk; params?: Record<string, unknown> }
/** A message to post to the view, and the buffers that go with it rather than being copied. */
export type Outgoing = { message: Success | Failure | Notification | HostRequest; transfer: ArrayBuffer[] }

/** JSON-RPC's codes: the bridge reads only `message` and `data`, but the number says what kind of failure it is. */
export const RPC = { unknownMethod: -32601, badParams: -32602, failed: -32000 } as const

/** A failure the bridge answers with. Thrown by a check or a handler; anything else thrown becomes one. */
export class BridgeError extends Error {
  problem: Problem
  rpc: number
  constructor(problem: Problem, rpc: number = RPC.failed) {
    super(problem.detail || problem.title)
    this.name = 'BridgeError'
    this.problem = problem
    this.rpc = rpc
  }
}

/** The params don't fit the schema, or go over a limit. */
export const misfit = (detail: string): BridgeError =>
  new BridgeError({ status: 400, code: CODES.misfit, title: 'The request doesn’t match the contract', detail }, RPC.badParams)
/** Something this app can't do yet, said plainly. */
export const notYet = (detail: string): BridgeError =>
  new BridgeError({ status: 501, code: CODES.notYet, title: 'Not supported yet', detail })

export const success = (id: number, result: unknown): Success => ({ jsonrpc: '2.0', id, result: result === undefined ? null : result })
export function failure(id: number, e: unknown): Failure {
  const err = e instanceof BridgeError ? e : new BridgeError(problemOf(e))
  return { jsonrpc: '2.0', id, error: { code: err.rpc, message: err.message || err.problem.title, data: err.problem } }
}
export const notification = (method: NotificationMethod, params?: Record<string, unknown>): Notification =>
  ({ jsonrpc: '2.0', method, ...(params && { params }) })

/** Anything thrown, as a problem: a BridgeError's own, one with a status and code (the app's Failed), or a plain error. */
export function problemOf(e: unknown): Problem {
  if (e instanceof BridgeError) return e.problem
  const f = e as { status?: unknown; code?: unknown; message?: unknown; fix?: unknown; title?: unknown; detail?: unknown } | null
  if (f && typeof f === 'object' && typeof f.code === 'string' && typeof f.status === 'number') {
    const title = typeof f.title === 'string' && f.title ? f.title : typeof f.message === 'string' && f.message ? f.message : f.code
    return {
      status: f.status, code: f.code, title,
      ...(typeof f.detail === 'string' && f.detail ? { detail: f.detail } : {}),
      ...(typeof f.fix === 'string' && f.fix ? { fix: f.fix } : {}),
    }
  }
  const message = e instanceof Error && e.message ? e.message : 'Something went wrong'
  return { status: 500, code: 'internal', title: message }
}

const isObject = (v: unknown): v is Record<string, unknown> => !!v && typeof v === 'object' && !Array.isArray(v) && !isBytes(v)
const isInt = (v: unknown): v is number => typeof v === 'number' && Number.isInteger(v)

/** What arrived on the port, or null to drop it. */
export type Incoming =
  | { kind: 'request'; request: Request }
  | { kind: 'answer'; id: number; result?: unknown; error?: unknown }
  /** `controls` sent without an id: nothing is answered. */
  | { kind: 'notice'; method: 'controls'; params?: Record<string, unknown> }

/** Sorts a message from the view: a request of its own, or its answer to one of the host's (back, control). */
export function parseMessage(m: unknown): Incoming | null {
  if (!isObject(m) || m.jsonrpc !== '2.0') return null
  if (m.method === 'controls' && m.id === undefined) return m.params === undefined || isObject(m.params) ? { kind: 'notice', method: 'controls', params: m.params as Record<string, unknown> | undefined } : null
  if (!isInt(m.id) || m.id < 1) return null
  if (typeof m.method === 'string') {
    if (m.params !== undefined && !isObject(m.params)) return null
    for (const k of Object.keys(m)) if (!['jsonrpc', 'id', 'method', 'params'].includes(k)) return null
    return { kind: 'request', request: m as Request }
  }
  if ('result' in m) return { kind: 'answer', id: m.id, result: m.result }
  if ('error' in m) return { kind: 'answer', id: m.id, error: m.error }
  return null
}

// ---------------------------------------------------------------- checking params

/** The length of a value written out as JSON, in UTF-8. */
export const jsonBytes = (v: unknown): number => new TextEncoder().encode(JSON.stringify(v) ?? '').length

export const isBytes = (v: unknown): v is ArrayBuffer | Blob =>
  v instanceof ArrayBuffer || (typeof Blob !== 'undefined' && v instanceof Blob)
const byteLength = (v: ArrayBuffer | Blob) => (v instanceof ArrayBuffer ? v.byteLength : v.size)

const OPERATION = /^[a-zA-Z][a-zA-Z0-9_.]{0,63}$/
const VIEW_NAME = /^[a-zA-Z][a-zA-Z0-9_-]{0,63}$/
const FILE_NAME = /^[^/\\:*?"<>|\u0000-\u001f]{1,120}$/
const MEDIA_TYPE = /^[a-z]+\/[a-z0-9.+-]+(; charset=utf-8)?$/
const PICTURES = ['poster', 'backdrop', 'logo', 'thumbnail', 'motion']
const TONES = ['info', 'success', 'warning', 'error']

function only(p: Record<string, unknown>, keys: string[], what: string) {
  for (const k of Object.keys(p)) if (!keys.includes(k)) throw misfit(`${what} has no ${k}`)
}
function text(v: unknown, name: string, min: number, max: number) {
  if (typeof v !== 'string' || v.length < min || v.length > max) throw misfit(`${name} is text of ${min} to ${max} characters`)
}
function pathAndQuery(p: Record<string, unknown>) {
  if (p.path !== undefined) {
    if (!isObject(p.path)) throw misfit('path is an object')
    for (const v of Object.values(p.path)) if (!(typeof v === 'string' || isInt(v))) throw misfit('path has text and whole numbers only')
  }
  if (p.query !== undefined) {
    if (!isObject(p.query)) throw misfit('query is an object')
    for (const v of Object.values(p.query)) if (!['string', 'number', 'boolean'].includes(typeof v)) throw misfit('query has text, numbers and true or false only')
  }
}
/** A view's params: text, numbers and true or false, at most 4 KB written out. */
export function checkViewParams(v: unknown) {
  if (v === undefined) return
  if (!isObject(v)) throw misfit('params is an object')
  if (!Object.values(v).every((x) => ['string', 'number', 'boolean'].includes(typeof x))) throw misfit('params has text, numbers and true or false only')
  if (jsonBytes(v) > LIMITS.viewParams) throw misfit('params is more than 4 KB')
}
const empty = (p: Record<string, unknown>, method: string) => { if (Object.keys(p).length) throw misfit(`${method} takes no params`) }

/**
 * Checks a request's params against the bridge's schema and the SDK's limits, before anything reaches the server.
 * Throws a BridgeError (WM3002, or WM5011 for a file over 64 MB) when they don't fit.
 */
export function checkParams(method: string, params: Record<string, unknown> | undefined): void {
  const p = params ?? {}
  switch (method) {
    case 'hello': case 'theme': case 'storage.keys': case 'settings.get': case 'reader.info': case 'reader.file': return empty(p, method)
    case 'reader.page':
      only(p, ['n'], method)
      if (!isInt(p.n) || p.n < 0 || p.n > 100000) throw misfit('n is a page, counted from 0')
      return
    case 'reader.chapter':
      only(p, ['path'], method)
      return text(p.path, 'path', 1, 1000)
    case 'reader.search':
      only(p, ['q'], method)
      return text(p.q, 'q', 1, 200)
    case 'reader.progress':
      only(p, ['position', 'total'], method)
      for (const k of ['position', 'total']) {
        const v = p[k]
        if (typeof v !== 'number' || !Number.isFinite(v) || v < 0) throw misfit(`${k} is a number, 0 or more`)
      }
      return
    case 'reader.report': {
      only(p, ['level', 'message', 'detail'], method)
      if (p.level !== 'error' && p.level !== 'warn' && p.level !== 'info') throw misfit('level is error, warn or info')
      text(p.message, 'message', 1, 200)
      if (p.detail === undefined) return
      if (!isObject(p.detail)) throw misfit('detail is an object')
      only(p.detail, ['stack', 'page'], 'detail')
      if (p.detail.stack !== undefined) text(p.detail.stack, 'stack', 0, 2000)
      if (p.detail.page !== undefined) text(p.detail.page, 'page', 0, 64)
      return
    }
    case 'call':
      if (!params) throw misfit('call takes params')
      only(p, ['operation', 'path', 'query', 'body', 'confirm'], 'call')
      if (p.confirm !== undefined) text(p.confirm, 'confirm', 1, LIMITS.confirm)
      if (typeof p.operation !== 'string' || !OPERATION.test(p.operation)) throw misfit('operation is an operationId')
      return pathAndQuery(p)
    case 'socket': case 'media':
      if (!params) throw misfit(`${method} takes params`)
      if (method === 'media' && 'stream' in p) {
        only(p, ['stream'], method)
        return text(p.stream, 'stream', 1, LIMITS.stream)
      }
      only(p, ['operationId', 'path', 'query'], method)
      if (typeof p.operationId !== 'string' || !OPERATION.test(p.operationId)) throw misfit('operationId is an operationId')
      return pathAndQuery(p)
    case 'navigate':
      if (!params) throw misfit('navigate takes params')
      only(p, ['view', 'page', 'params'], 'navigate')
      if (('view' in p) === ('page' in p)) throw misfit('navigate takes exactly one of view and page')
      if ('view' in p && (typeof p.view !== 'string' || !VIEW_NAME.test(p.view))) throw misfit('view is a view’s name')
      if ('page' in p) text(p.page, 'page', 1, LIMITS.page)
      return checkViewParams(p.params)
    case 'play':
      if (!params) throw misfit('play takes params')
      only(p, ['item', 'stream', 'at', 'mini'], 'play')
      if (('item' in p) === ('stream' in p)) throw misfit('play takes exactly one of item and stream')
      if ('item' in p) text(p.item, 'item', 1, LIMITS.item)
      if ('stream' in p && (typeof p.stream !== 'string' || p.stream.length > LIMITS.stream || !/^https?:\/\//.test(p.stream))) throw misfit('stream is an http or https address')
      if (p.at !== undefined && (typeof p.at !== 'number' || !(p.at >= 0))) throw misfit('at is seconds, 0 or more')
      if (p.mini !== undefined && typeof p.mini !== 'boolean') throw misfit('mini is true or false')
      return
    case 'cast':
      only(p, ['item', 'view', 'params'], 'cast')
      if ('item' in p && 'view' in p) throw misfit('cast takes an item or a view, not both')
      if ('item' in p) text(p.item, 'item', 1, LIMITS.item)
      if ('view' in p && (typeof p.view !== 'string' || !VIEW_NAME.test(p.view))) throw misfit('view is a view’s name')
      return checkViewParams(p.params)
    case 'notify':
      if (!params) throw misfit('notify takes params')
      only(p, ['text', 'tone'], 'notify')
      text(p.text, 'text', 0, LIMITS.notify)
      if (p.tone !== undefined && !TONES.includes(p.tone as string)) throw misfit('tone is info, success, warning or error')
      return
    case 'controls':
      if (!params) throw misfit('controls takes params')
      only(p, ['actions'], 'controls')
      if (!Array.isArray(p.actions)) throw misfit('actions is a list')
      return
    case 'key':
      if (!params) throw misfit('key takes params')
      only(p, ['key'], 'key')
      if (!(HANDED_KEYS as readonly unknown[]).includes(p.key)) throw misfit('key is one the view can hand back: Escape, GoBack, BrowserBack, an arrow or a media key')
      return
    case 'resize':
      if (!params) throw misfit('resize takes params')
      only(p, ['height'], 'resize')
      if (!isInt(p.height) || p.height < 0 || p.height > LIMITS.height) throw misfit('height is a whole number of pixels, 0 to 20000')
      return
    case 'image':
      if (!params) throw misfit('image takes params')
      only(p, ['item', 'kind', 'width'], 'image')
      text(p.item, 'item', 1, LIMITS.item)
      if (p.kind !== undefined && !PICTURES.includes(p.kind as string)) throw misfit('kind is poster, backdrop, logo, thumbnail or motion')
      if (p.width !== undefined && (!isInt(p.width) || p.width < 1 || p.width > LIMITS.width)) throw misfit('width is 1 to 4096 pixels')
      return
    case 'images': {
      if (!params) throw misfit('images takes params')
      only(p, ['items', 'kind', 'width'], 'images')
      const items = p.items
      if (!Array.isArray(items) || items.length < 1 || items.length > LIMITS.images) throw misfit('items is a list of 1 to 200 items')
      for (const item of items) text(item, 'item', 1, LIMITS.item)
      if (new Set(items).size !== items.length) throw misfit('items names each item once')
      if (p.kind !== undefined && (p.kind === 'motion' || !PICTURES.includes(p.kind as string))) throw misfit('kind is poster, backdrop, logo or thumbnail')
      if (p.width !== undefined && (!isInt(p.width) || p.width < 1 || p.width > LIMITS.width)) throw misfit('width is 1 to 4096 pixels')
      return
    }
    case 'pickImage':
      if (!params) throw misfit('pickImage takes params')
      only(p, ['kind', 'query'], 'pickImage')
      if (p.kind !== 'logo') throw misfit('kind is logo')
      if (p.query !== undefined) text(p.query, 'query', 0, LIMITS.pickQuery)
      return
    case 'close':
      only(p, ['result'], 'close')
      if ('result' in p && jsonBytes(p.result) > LIMITS.closeResult) throw misfit('The result is more than 64 KB')
      return
    case 'save': {
      if (!params) throw misfit('save takes params')
      only(p, ['name', 'type', 'data'], 'save')
      if (typeof p.name !== 'string' || !FILE_NAME.test(p.name) || p.name === '.' || p.name === '..') throw misfit('name is a file name with no folder, at most 120 characters')
      if (typeof p.type !== 'string' || p.type.length > LIMITS.saveType || !MEDIA_TYPE.test(p.type)) throw misfit('type is a media type such as text/csv; charset=utf-8')
      const size = typeof p.data === 'string' ? new TextEncoder().encode(p.data).length : isBytes(p.data) ? byteLength(p.data) : -1
      if (size < 0) throw misfit('data is text, an ArrayBuffer or a Blob')
      if (size > LIMITS.save) throw new BridgeError({ status: 413, code: CODES.tooBig, title: 'The file is more than 64 MB' }, RPC.badParams)
      return
    }
    case 'storage.get': case 'storage.remove':
      if (!params) throw misfit(`${method} takes params`)
      only(p, ['key'], method)
      return storageKey(p.key)
    case 'storage.set':
      if (!params) throw misfit('storage.set takes params')
      only(p, ['key', 'value'], 'storage.set')
      storageKey(p.key)
      if (!('value' in p)) throw misfit('storage.set takes a value')
      if (jsonBytes(p.value) > LIMITS.storageValue) throw misfit('The value is more than 64 KB')
      return
    case 'settings.save':
      if (!params) throw misfit('settings.save takes params')
      only(p, ['values'], 'settings.save')
      if (!isObject(p.values)) throw misfit('values is an object')
      if (jsonBytes(p.values) > LIMITS.settings) throw misfit('The values are more than 64 KB')
      return
  }
}

function storageKey(key: unknown) {
  text(key, 'key', 1, LIMITS.storageKey)
  // The server keeps a key as one segment of its address, which can't be . or ..
  if (key === '.' || key === '..') throw misfit('key can’t be . or ..')
}

// ---------------------------------------------------------------- what the handlers are given

export type PathValues = Record<string, string | number>
export type QueryValues = Record<string, string | number | boolean>
export type ViewParams = Record<string, string | number | boolean>
export type CallParams = { operation: string; path?: PathValues; query?: QueryValues; body?: unknown; confirm?: string }
export type AddressParams = { operationId: string; path?: PathValues; query?: QueryValues }
export type NavigateParams = { view: string; params?: ViewParams } | { page: string; params?: ViewParams }
export type PlayParams = { item?: string; stream?: string; at?: number; mini?: boolean }
export type ImageParams = { item: string; kind?: 'poster' | 'backdrop' | 'logo' | 'thumbnail' | 'motion'; width?: number }
export type ImagesParams = { items: string[]; kind?: 'poster' | 'backdrop' | 'logo' | 'thumbnail'; width?: number }
export type ImageAnswer = { item: string; url: string } | { item: string; error: { code: string; message: string } }

/**
 * Many items' pictures, signed as image signs one, a few at a time; in the order asked. An item that fails carries its
 * own error, and the rest still come.
 */
export async function imagesOf(p: ImagesParams, h: Pick<Handlers, 'image'>, atOnce: number = LIMITS.imagesAtOnce): Promise<ImageAnswer[]> {
  const out: ImageAnswer[] = new Array(p.items.length)
  let next = 0
  const one = async (i: number) => {
    const item = p.items[i]
    try {
      out[i] = { item, url: (await h.image({ item, ...(p.kind ? { kind: p.kind } : {}), ...(p.width ? { width: p.width } : {}) })).url }
    } catch (e) {
      const problem = problemOf(e)
      out[i] = { item, error: { code: problem.code, message: problem.detail || problem.title } }
    }
  }
  const worker = async () => { while (next < p.items.length) await one(next++) }
  await Promise.all(Array.from({ length: Math.min(atOnce, p.items.length) }, worker))
  return out
}
export type SaveParams = { name: string; type: string; data: string | ArrayBuffer | Blob }

export type ReportParams = { level: 'error' | 'warn' | 'info'; message: string; detail?: { stack?: string; page?: string } }

/** The reader calls, all about the one book the view was opened for. */
export interface ReaderCalls {
  info(): Promise<Record<string, unknown>>
  page(n: number): Promise<{ url: string }>
  chapter(path: string): Promise<{ url: string }>
  file(): Promise<{ url: string; size: number }>
  search(q: string): Promise<{ hits: unknown[] }>
  progress(position: number, total: number): Promise<void>
  report(p: ReportParams): void
}

/** What the host does for each method. ViewFrame gives the real ones; tests give their own. */
export interface Handlers {
  hello(): Hello | Promise<Hello>
  theme(): Theme
  call(p: CallParams): Promise<unknown>
  socket(p: AddressParams): Promise<{ url: string }>
  /** A route of the module's that streams, or a stream it started: the address its answer gave. */
  media(p: AddressParams | { stream: string }): Promise<{ url: string }>
  image(p: ImageParams): Promise<{ url: string }>
  navigate(p: NavigateParams): void | Promise<void>
  play(p: PlayParams): void | Promise<void>
  notify(p: { text: string; tone?: string }): void
  resize(p: { height: number }): void
  /** A key the view didn't use, handed back to the app. */
  key(name: HandedKey): void
  /** What the view takes from a remote and the media keys, from now on. */
  controls(actions: Action[]): void
  close(p: { result?: unknown }): void | Promise<void>
  save(p: SaveParams): Promise<{ saved: boolean }>
  storageGet(key: string): Promise<unknown>
  storageSet(key: string, value: unknown): Promise<void>
  storageRemove(key: string): Promise<void>
  storageKeys(): Promise<string[]>
  settingsGet(): Promise<Record<string, unknown>>
  settingsSave(values: Record<string, unknown>): Promise<Record<string, unknown>>
  /** Only for a view opened as a reader; throws when its book isn't one the view reads (readerOf). */
  reader?(): ReaderCalls | null
}

/**
 * The book a view was opened to read: null when it is no reader or was opened for no item (WM4015). Throws WM4019 for a
 * format its entry in extends.readers doesn't list.
 */
export function readerOf(m: Pick<ModuleViews, 'readers'>, view: string, params: Record<string, unknown>): { item: string; format: string } | null {
  const entries = m.readers.filter((r) => r.view === view)
  const { item, format } = params
  if (!entries.length || typeof item !== 'string' || !item || typeof format !== 'string') return null
  if (!entries.some((r) => r.formats.includes(format))) {
    throw new BridgeError({ status: 400, code: CODES.wrongFormat, title: 'Not a book this view reads', detail: `The view doesn’t read ${format}` })
  }
  return { item, format }
}

/** Checks a request and runs it with the handlers. Resolves with the result; rejects with a BridgeError. */
export async function route(req: Request, h: Handlers): Promise<unknown> {
  const { method } = req
  if (!(METHODS as readonly string[]).includes(method)) {
    throw new BridgeError({ status: 404, code: CODES.misfit, title: 'No such method', detail: `The bridge has no ${method}` }, RPC.unknownMethod)
  }
  let reader: ReaderCalls | null = null
  if (method.startsWith('reader.')) {
    reader = h.reader?.() ?? null
    if (!reader) throw new BridgeError({ status: 400, code: CODES.notReader, title: 'Not a reader view', detail: 'This view wasn’t opened to read a book' })
  }
  checkParams(method, req.params)
  const p = (req.params ?? {}) as never
  switch (method as Method) {
    case 'hello': return h.hello()
    case 'theme': return h.theme()
    case 'call': return h.call(p)
    case 'socket': return h.socket(p)
    case 'media': return h.media(p)
    case 'image': return h.image(p)
    case 'images': return { images: await imagesOf(p as ImagesParams, h) }
    case 'navigate': await h.navigate(p); return {}
    case 'play': await h.play(p); return {}
    // Remote control isn't in the contract yet: no device to offer.
    case 'cast': return { cancelled: true }
    // No logos to choose from yet (LAY-046): the person cancelled.
    case 'pickImage': return null
    case 'notify': h.notify(p); return {}
    case 'resize': h.resize(p); return {}
    case 'controls': h.controls(actionsOf((p as { actions: unknown }).actions)); return {}
    case 'key': h.key((p as { key: HandedKey }).key); return {}
    case 'close': await h.close(p); return {}
    case 'save': return h.save(p)
    case 'storage.get': {
      const value = await h.storageGet((p as { key: string }).key)
      return value === undefined ? {} : { value }
    }
    case 'storage.set': await h.storageSet((p as { key: string }).key, (p as { value: unknown }).value ?? null); return {}
    case 'storage.remove': await h.storageRemove((p as { key: string }).key); return {}
    case 'storage.keys': return { keys: await h.storageKeys() }
    case 'settings.get': return { values: await h.settingsGet() }
    case 'settings.save': return { values: await h.settingsSave((p as { values: Record<string, unknown> }).values) }
    case 'reader.info': return reader!.info()
    case 'reader.page': return reader!.page((p as { n: number }).n)
    case 'reader.chapter': return reader!.chapter((p as { path: string }).path)
    case 'reader.file': return reader!.file()
    case 'reader.search': return reader!.search((p as { q: string }).q)
    case 'reader.progress': {
      const at = p as { position: number; total: number }
      await reader!.progress(at.position, at.total)
      return {}
    }
    case 'reader.report': reader!.report(p as ReportParams); return {}
  }
  throw notYet(`The app doesn’t answer ${method} yet`)
}

/** The answer to post for a request: its result (with any bytes to transfer) or its failure. */
export async function answer(req: Request, h: Handlers): Promise<Outgoing> {
  try {
    const result = await route(req, h)
    return { message: success(req.id, result), transfer: result instanceof ArrayBuffer ? [result] : [] }
  } catch (e) {
    return { message: failure(req.id, e), transfer: [] }
  }
}

/** A view's answer to the app: done or not its own, and for control also that it can't now (the view stays). */
export type ViewAnswer = boolean | 'refused' | 'silent'

/**
 * The host's side of one port: answers the view's requests, tells it things, and asks it (back, control) with a second
 * for the answer, and 15 for control with stop. `post` sends on the port.
 */
export function createBridge(h: Handlers, post: (out: Outgoing) => void, askMs: number = LIMITS.askMs, stopMs: number = LIMITS.stopMs) {
  let last = 0
  const waiting = new Map<number, (answer: unknown) => void>()
  return {
    /** A message from the port. Resolves when it has been answered (or dropped). */
    async receive(data: unknown): Promise<void> {
      const m = parseMessage(data)
      if (!m) return
      if (m.kind === 'notice') {
        // One that doesn't fit is dropped, as any notification is.
        try { checkParams(m.method, m.params); h.controls(actionsOf(m.params?.actions)) } catch { /* dropped */ }
        return
      }
      if (m.kind === 'answer') {
        const done = waiting.get(m.id)
        if (done) { waiting.delete(m.id); done(m.result) }
        return
      }
      post(await answer(m.request, h))
    },
    tell(method: NotificationMethod, params?: Record<string, unknown>) {
      post({ message: notification(method, params), transfer: [] })
    },
    /**
     * True when the view says it handled it, 'refused' when it can't now; false when it says otherwise or nothing in
     * time. No answer to stop is 'silent': a view that may still be saving isn't closed without the person.
     */
    ask(method: HostAsk, params?: Record<string, unknown>): Promise<ViewAnswer> {
      return new Promise((resolve) => {
        const id = ++last
        const stop = method === 'control' && params?.action === 'stop'
        const late = setTimeout(() => { waiting.delete(id); resolve(stop ? 'silent' : false) }, stop ? stopMs : askMs)
        waiting.set(id, (answer) => { clearTimeout(late); resolve(answer === 'refused' ? 'refused' : answer === true) })
        post({ message: { jsonrpc: '2.0', id, method, ...(params && { params }) }, transfer: [] })
      })
    },
    /** Stops waiting for answers: the frame went. */
    end() {
      for (const done of [...waiting.values()]) done(false)
      waiting.clear()
    },
  }
}
export type Bridge = ReturnType<typeof createBridge>

// ---------------------------------------------------------------- hello and the theme

export const TOKEN_KEYS = ['surface', 'surfaceRaised', 'text', 'textMuted', 'accent', 'onAccent', 'border', 'field', 'danger', 'focus', 'radius', 'font'] as const
export type ThemeTokens = {
  surface: string; surfaceRaised: string; text: string; textMuted: string; accent: string; onAccent: string
  border: string; field: string; danger: string; focus: string; radius: number; font: string
}
/** controlRadius: the look's button corner in pixels, left out when it is the radius. headingEnd: how wide the app's buttons over an ownHeading view's first row are, in pixels; left out when there are none. */
export type Theme = { mode: 'light' | 'dark'; tokens: ThemeTokens; headingEnd?: number; controlRadius?: number }

/** Which of the app's CSS variables each token is read from. */
export const TOKEN_SOURCES: Record<(typeof TOKEN_KEYS)[number], string> = {
  surface: '--bg', surfaceRaised: '--bg-2', text: '--fg', textMuted: '--fg-2', accent: '--accent', onAccent: '--accent-fg',
  border: '--border', field: '--bg-3', danger: '--danger', focus: '--focus', radius: '--radius', font: '--font',
}
// The browser's own colours, for a variable a theme leaves empty: every token is always there.
const FALLBACK: Record<string, string> = {
  surface: 'Canvas', surfaceRaised: 'Canvas', text: 'CanvasText', textMuted: 'GrayText', accent: 'Highlight', onAccent: 'HighlightText',
  border: 'GrayText', field: 'Field', danger: 'CanvasText', focus: 'Highlight', font: 'system-ui, sans-serif',
}

const FONT_MAX = 200
/** A font list the schema has room for: the look's own names first, as many as fit, and the list's last one (serif, monospace). */
export function shortFont(list: string): string {
  if (list.length <= FONT_MAX) return list
  const names = list.split(',').map((n) => n.trim()).filter(Boolean)
  const last = names.pop() ?? ''
  let kept = ''
  for (const n of names) {
    if (kept.length + n.length + last.length + 4 > FONT_MAX) break
    kept += `${n}, `
  }
  return kept + last
}

/**
 * The theme as the bridge gives it, from the app's CSS variables: `read` answers a variable's value, already worked out
 * (a colour the frame has made a plain rgb() of). Exactly the twelve tokens, each within the schema's lengths.
 */
export function themeFrom(read: (variable: string) => string, mode: string): Theme {
  const tokens = {} as Record<string, string | number>
  for (const key of TOKEN_KEYS) {
    const raw = (read(TOKEN_SOURCES[key]) || '').trim()
    if (key === 'radius') {
      const n = parseFloat(raw)
      tokens.radius = Number.isFinite(n) && n >= 0 ? n : 8
      continue
    }
    const value = key === 'font' ? shortFont(raw) : raw
    tokens[key] = value && value.length <= (key === 'font' ? FONT_MAX : 64) ? value : FALLBACK[key]
  }
  const control = parseFloat(read('--r-md') || '')
  const own = Number.isFinite(control) && control >= 0 && control !== tokens.radius ? { controlRadius: control } : {}
  return { mode: mode === 'light' ? 'light' : 'dark', tokens: tokens as unknown as ThemeTokens, ...own }
}

export type Device = 'tv' | 'phone' | 'tablet' | 'desktop' | 'web'
export type Platform = 'web' | 'ios' | 'tvos' | 'macos' | 'android' | 'androidtv' | 'windows' | 'linux'
export type Person = { id: string; name: string; profile?: string; admin: boolean }
/** The server's name in its parts, so that a view can say where it goes back to in the name's own colours. */
export type ServerName = { name: string; parts: { text: string; accent?: boolean; color?: string; gradient?: { stops: string[]; angle: number } }[] }
export type Hello = { api: string; module: string; view: string; server?: ServerName; params?: Record<string, unknown>; person: Person; device: Device; platform: Platform; theme: Theme; locale: string; can: string[] }

// What this app can do that not every host can (hello's can). It has no cast or share dialog for views.
const CAN = ['people']

const DEVICES: Device[] = ['tv', 'phone', 'tablet', 'desktop', 'web']
/** The app's form factor as the bridge names a device. */
export const deviceOf = (formFactor: string): Device => (DEVICES.includes(formFactor as Device) ? formFactor as Device : 'web')
/** The browser is `web`; the desktop app around it is the system it runs on. */
export function platformOf(desktopShell: boolean, userAgent: string): Platform {
  if (!desktopShell) return 'web'
  if (/\bWindows\b/.test(userAgent)) return 'windows'
  if (/\b(?:Macintosh|Mac OS X)\b/.test(userAgent)) return 'macos'
  if (/\b(?:Linux|X11)\b/.test(userAgent)) return 'linux'
  return 'web'
}

/** The answer to hello. `params` over 16 KB is a mistake of whoever opened the view, and is refused. */
export function buildHello(o: {
  module: Pick<ModuleViews, 'module' | 'api'>; view: string; params?: Record<string, unknown>
  person: { id: string; name: string; profile?: string; admin: boolean }
  device: string; platform: Platform; theme: Theme; locale: string; server?: ServerName
}): Hello {
  const params = o.params ?? {}
  if (jsonBytes(params) > LIMITS.openParams) throw misfit('What opened the view is more than 16 KB')
  return {
    api: o.module.api, module: o.module.module, view: o.view, params,
    person: { id: o.person.id, name: o.person.name, ...(o.person.profile ? { profile: o.person.profile } : {}), admin: o.person.admin },
    device: deviceOf(o.device), platform: o.platform, theme: o.theme, locale: o.locale || 'en', can: [...CAN], ...(o.server ? { server: o.server } : {}),
  }
}

// ---------------------------------------------------------------- the module's routes

/** The route a view names by its operationId, from listViews' operations. Throws when this account may not call it. */
/**
 * The path of a stream the module started, from the address it gave the view: this server's own playlist of one, and
 * nothing else on it. Whether it is this person's is the server's to say when it signs it.
 */
export function moduleStreamPath(address: string, base: string): string {
  let at: URL
  try { at = new URL(address, base) } catch { throw misfit('stream is an address the module gave') }
  if (at.origin !== new URL(base).origin || !/^\/api\/v2\/module-transcodes\/[A-Za-z0-9_-]+\/index\.m3u8$/.test(at.pathname)) throw misfit('stream is the address of a stream this module started')
  return at.pathname
}

export function findOperation(m: Pick<ModuleViews, 'operations'>, id: string, use: 'call' | 'socket' | 'media'): ViewOperation {
  const op = m.operations.find((o) => o.id === id)
  if (!op) throw new BridgeError({ status: 404, code: CODES.misfit, title: 'No such operation', detail: `The module has no ${id} this account may call` })
  if (use === 'call' && op.socket) throw misfit(`${id} is a socket: open it with socket()`)
  if (use === 'socket' && (!op.socket || op.method.toUpperCase() !== 'GET')) throw misfit(`${id} isn’t a socket route`)
  if (use === 'media' && (op.socket || op.method.toUpperCase() !== 'GET')) throw misfit(`${id} isn’t a GET route that streams`)
  return op
}

/** A route's path with its {parameters} filled in and its query after it, such as /rooms/4/live?since=x. */
export function fillRoute(template: string, path: PathValues = {}, query: QueryValues = {}): string {
  const filled = template.replace(/\{([^}]+)\}/g, (_, name: string) => {
    const v = path[name]
    if (v === undefined || v === '') throw misfit(`path needs ${name}`)
    return encodeURIComponent(String(v))
  })
  const q = new URLSearchParams()
  for (const [k, v] of Object.entries(query)) q.append(k, String(v))
  const s = q.toString()
  return s ? `${filled}?${s}` : filled
}

/** Whether a call's answer is bytes (an ArrayBuffer) rather than JSON, by its content type. */
export function isBinaryType(contentType: string | null | undefined): boolean {
  const t = (contentType ?? '').split(';')[0].trim().toLowerCase()
  return /^(image|audio|video)\//.test(t) || t === 'application/octet-stream'
}

/** A signed address relative to the server, made whole for the view: ws: or wss: for a socket. */
export function wholeAddress(url: string, base: string, socket: boolean): string {
  const u = new URL(url, base)
  if (socket) u.protocol = u.protocol === 'https:' ? 'wss:' : 'ws:'
  return u.toString()
}

/** What a dialog gives, checked before it goes to whoever opened it. A message when it doesn't fit, else null. */
export function badResult(gives: string | undefined, result: unknown): string | null {
  if (gives !== 'folders' || result === undefined) return null
  if (!isObject(result) || !Array.isArray(result.folders)) return 'A folders dialog closes with {folders: [paths]}'
  if (!result.folders.every((f) => typeof f === 'string' && f.length > 0 && (f.startsWith('/') || /^[A-Za-z]:[\\/]/.test(f) || f.startsWith('\\\\')))) {
    return 'Each folder is a whole path on the server'
  }
  return null
}

// ---------------------------------------------------------------- addresses in the app

/** The app's address of a view: /views/:module/:view, with its params in the query as JSON. */
export function viewPath(module: string, view: string, params?: Record<string, unknown>): string {
  const base = `/views/${encodeURIComponent(module)}/${encodeURIComponent(view)}`
  return params && Object.keys(params).length ? `${base}?params=${encodeURIComponent(JSON.stringify(params))}` : base
}

/**
 * A view's params from its address: `?params=` holding a JSON object (what viewPath writes), else each query value as
 * text (a link written by hand, such as ?item=12). Throws when they don't fit or are more than 16 KB.
 */
export function paramsFromSearch(search: string): Record<string, unknown> {
  const q = new URLSearchParams(search)
  const json = q.get('params')
  let params: Record<string, unknown>
  if (json !== null) {
    let parsed: unknown
    try { parsed = JSON.parse(json) } catch { throw misfit('params isn’t JSON') }
    if (!isObject(parsed)) throw misfit('params is an object')
    params = parsed
  } else {
    params = {}
    for (const [k, v] of q) params[k] = v
  }
  if (jsonBytes(params) > LIMITS.openParams) throw misfit('params is more than 16 KB')
  return params
}

/** A rule of the app's address table (sdui/routes.ts), as far as finding a page's address needs it. */
export type PageRule = { route: string; page?: string; params?: Record<string, string> }

/**
 * The app's address of an SDUI page by its id, with params: the first rule that draws that page and whose {parts} the
 * params fill; the rest go in the query. A page with no rule of its own opens at /page/{id}.
 */
export function pagePath(page: string, params: ViewParams = {}, rules: PageRule[]): string {
  const values: Record<string, string> = Object.fromEntries(Object.entries(params).map(([k, v]) => [k, String(v)]))
  for (const rule of rules) {
    if (rule.page !== page) continue
    const used = new Set<string>()
    let ok = true
    const path = rule.route.replace(/\{([^}]+)\}/g, (_, name: string) => {
      const from = Object.entries(rule.params ?? {}).find(([, v]) => v === `{${name}}`)?.[0] ?? name
      const v = values[from]
      if (!v) { ok = false; return '' }
      used.add(from)
      return encodeURIComponent(v)
    })
    if (!ok) continue
    return withSearch(path, values, used)
  }
  return withSearch(`/page/${encodeURIComponent(page)}`, values, new Set())
}
function withSearch(path: string, values: Record<string, string>, used: Set<string>): string {
  const q = new URLSearchParams()
  for (const [k, v] of Object.entries(values)) if (!used.has(k)) q.append(k, v)
  const s = q.toString()
  return s ? `${path}?${s}` : path
}

// ---------------------------------------------------------------- players

/**
 * The view that plays an item: one of the module that says what the item is (Item.module) first, else the first in
 * listViews' order; in both by the module's own word for the item (moduleKind), then by its kind. Null for the app's own
 * player.
 */
export function playTarget(list: ViewList | null | undefined, kind: string | undefined, of?: { module?: string; moduleKind?: string }): { module: string; view: string } | null {
  if (!list) return null
  const kinds = [of?.moduleKind, kind].filter((k): k is string => !!k)
  const own = list.modules.filter((m) => m.module === of?.module)
  for (const among of [own, list.modules]) {
    for (const k of kinds) {
      for (const m of among) {
        for (const p of m.players) {
          if (p.mediaKinds.includes(k) && m.views.some((v) => v.name === p.view)) return { module: m.module, view: p.view }
        }
      }
    }
  }
  return null
}

/** Whether any module plays anything: when none does, Play needn't learn the item's kind. */
export const anyPlayers = (list: ViewList | null | undefined): boolean => !!list?.modules.some((m) => m.players.length > 0)

// ---------------------------------------------------------------- readers

/** The module's reader view for a book of this format; null when the module has none. */
export function readerTarget(list: ViewList | null | undefined, module: string, format: string): { module: string; view: string } | null {
  const m = list?.modules.find((x) => x.module === module)
  const entry = m?.readers.find((r) => r.formats.includes(format) && m.views.some((v) => v.name === r.view))
  return entry ? { module, view: entry.view } : null
}

/** What GET /items/{id}/reader says of a book. */
export type Reading = {
  format: string; title: string; module: string; pages?: number; spine?: string[]
  toc?: { title: string; href: string }[]; words?: number[]; author?: string; language?: string
}

/** A reader view's params (hello's): the book, and where this person stopped (kept in thousandths as progress). */
export function readerParams(item: { id: string; year?: number; progress?: { positionMs: number } }, reading: Reading): Record<string, unknown> {
  return {
    item: item.id, format: reading.format, key: item.id, start: (item.progress?.positionMs ?? 0) / 1000,
    book: { title: reading.title, ...(reading.author ? { author: reading.author } : {}), ...(item.year ? { year: item.year } : {}) },
  }
}

/** ReaderInfo, as reader.info answers it: what the book has and nothing else. */
export function readerInfo(r: Reading): Record<string, unknown> {
  const { pages, spine, toc, words } = r
  return Object.fromEntries(Object.entries({ pages, spine, toc, words }).filter(([, v]) => v !== undefined))
}

/** The size of a whole file from the Content-Range of a part of it, such as bytes 0-0/5120. */
export function sizeFromRange(contentRange: string | null): number | null {
  const m = /^bytes \d+-\d+\/(\d+)$/.exec(contentRange ?? '')
  return m ? Number(m[1]) : null
}

// ---------------------------------------------------------------- the player's keys

export type ControlParams = { action: Action; value?: number }

/** How far Rewind and FastForward skip, in seconds: as far as the app's own player does. */
export const SKIP_SECONDS = 10

/**
 * The keys a view hands back when it didn't use them (`key`). Escape and the Back keys are the app's own Back, without
 * asking the view `back` again; the media keys go to the app's player; an arrow moves focus on from that side of the view.
 */
export const HANDED_KEYS = [
  'Escape', 'GoBack', 'BrowserBack', 'MediaPlayPause', 'MediaPlay', 'MediaPause', 'MediaStop', 'MediaTrackNext',
  'MediaTrackPrevious', 'MediaRewind', 'MediaFastForward', 'ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown',
] as const
export type HandedKey = (typeof HANDED_KEYS)[number]
export const isBackKeyName = (k: HandedKey): boolean => k === 'Escape' || k === 'GoBack' || k === 'BrowserBack'
export const isArrowName = (k: HandedKey): boolean => k.startsWith('Arrow')

/**
 * The keys a player view is asked about (`control`), as the remote, a keyboard's media keys and a headset send them.
 * Rewind and fast-forward aren't here: the bridge's seek is to a time, which only the view knows, so those keys stay
 * the app's (see the report on #1195 for the schema it would need). Volume keys stay the system's.
 */
export const CONTROL_KEYS: Record<string, ControlParams> = {
  MediaPlayPause: { action: 'play' },
  MediaPlay: { action: 'play' },
  MediaPause: { action: 'pause' },
  MediaStop: { action: 'stop' },
  MediaTrackNext: { action: 'next' },
  MediaTrackPrevious: { action: 'previous' },
  MediaRewind: { action: 'skip', value: -SKIP_SECONDS },
  MediaFastForward: { action: 'skip', value: SKIP_SECONDS },
}

/**
 * What a key asks of a player view, or null when it is no player key. Play/pause is one key: it asks `pause` while the
 * view is known to be playing and `play` otherwise, as the view can't be asked which.
 */
export function controlOfKey(key: string, playing: boolean): ControlParams | null {
  const c = CONTROL_KEYS[key]
  if (!c) return null
  if (key === 'MediaPlayPause') return { action: playing ? 'pause' : 'play' }
  return { ...c }
}

/** The player view that a module's view is, if it is one: the kinds it plays. */
export const isPlayerView = (m: Pick<ModuleViews, 'players'>, view: string): boolean => m.players.some((p) => p.view === view)

/** Whether a view a page places opens over the whole window instead: it plays something, or asks for the full screen. */
export const fillsWindow = (m: Pick<ModuleViews, 'players'>, view: { name: string; features?: string[] }): boolean =>
  isPlayerView(m, view.name) || !!view.features?.includes('fullscreen')
