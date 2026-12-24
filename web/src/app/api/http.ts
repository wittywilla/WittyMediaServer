// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Carries the generated calls (client.generated.ts) to the server. The sign-in is a cookie no script can read, so
// nothing here knows it; only the moment after signing in has a token, to hand it in for that cookie.

export type Options = {
  signal?: AbortSignal
  /** More request headers, such as If-None-Match. */
  headers?: Record<string, string>
  /**
   * For a call whose body may be out of date by the time the password was given (confirm_needed): asked then, once, for
   * the body to send instead. When it rejects, nothing more is sent and the call fails with that. Without it, the same
   * body is sent again.
   */
  renew?: () => Promise<unknown>
}

export interface Http {
  json<T>(method: string, path: string, body?: unknown, options?: Options): Promise<T>
  none(method: string, path: string, body?: unknown, options?: Options): Promise<void>
  raw(method: string, path: string, body?: unknown, options?: Options): Promise<Response>
  /** Sends bytes as they are, with their content type, such as a picture to keep. */
  upload(method: string, path: string, body: Blob | ArrayBuffer | Uint8Array, contentType: string, options?: Options): Promise<Response>
}

export const BASE = '/api/v2'

/**
 * The server's address as given to other people and devices: links, QR codes, "open this on a computer". Requests don't
 * use it; they are paths on the page's own origin (BASE).
 */
export const serverOrigin = () => window.location.origin

/** Why a call failed, in words fit to show. `code` is the contract's word for it, or `unreachable`. */
export class Failed extends Error {
  readonly code: string
  readonly status: number
  /** The server's heading for the refusal, and what it says under it. */
  readonly title?: string
  readonly detail?: string
  /** The part of the request that was wrong, such as `/name`. */
  readonly field?: string
  /** What to do about it, when the server knows. */
  readonly fix?: string
  /** How many seconds to wait before trying again. */
  readonly wait?: number
  /** When to try again, where the server says (retryAt). */
  readonly retryAt?: string
  /** With pairing_pin: how many wrong PINs are left. */
  readonly triesLeft?: number
  /** The answer's X-Request-Id, which the server's log has too. */
  readonly request?: string

  constructor(code: string, status: number, message: string, more: { title?: string; detail?: string; field?: string; fix?: string; wait?: number; retryAt?: string; triesLeft?: number; request?: string } = {}) {
    super(message)
    this.name = 'Failed'
    this.code = code
    this.status = status
    this.title = more.title
    this.detail = more.detail
    this.field = more.field
    this.fix = more.fix
    this.wait = more.wait
    this.retryAt = more.retryAt
    this.triesLeft = more.triesLeft
    this.request = more.request
  }
}

/** What the server holds someone back for: two-step sign-in has to be set up first, or it is asked away from home. */
export type Held = 'setup' | 'away'
export const heldBy = (status: number, code: string | undefined): Held | undefined =>
  status !== 403 ? undefined : code === 'two_factor_setup' ? 'setup' : code === 'two_factor_away' ? 'away' : undefined

let holding: ((held: Held) => void) | undefined
let faulted: ((fault: Failed) => void) | undefined
/** The session is told of every such refusal, here and nowhere else. */
export const onHeld = (told: typeof holding) => { holding = told }
/** The error reporter is told when the server itself failed. */
export const onFault = (told: typeof faulted) => { faulted = told }
/** For what sends without `connect` (an upload, a module's view): every refused answer comes past here. */
export function noteRefusal(status: number, code: string | undefined) {
  const held = heldBy(status, code)
  if (held) holding?.(held)
}

type Settings = {
  fetch?: typeof fetch
  /** The language the app is in, for what the server says when a call fails. */
  language?: () => string
  /** Only for the moment after signing in. */
  token?: string
  /** Told when the server says nobody is signed in. */
  signedOut?: () => void
  /** Asked when the server wants the password again (confirm_needed). True once it's confirmed: the call is made again. */
  confirm?: () => Promise<boolean>
}

// The device's own time zone and 12 or 24 hour clock, so times the server writes read as they do here. Asked each
// time: a device can be carried into another zone.
export function deviceTime(): Record<string, string> {
  const { timeZone } = new Intl.DateTimeFormat().resolvedOptions()
  const { hourCycle } = new Intl.DateTimeFormat(undefined, { hour: 'numeric' }).resolvedOptions()
  const clock = hourCycle === 'h11' || hourCycle === 'h12' ? 'h12' : 'h24'
  return { ...(timeZone ? { 'X-Witty-Time-Zone': timeZone } : {}), 'X-Witty-Clock': clock }
}

/** The server this page came from. */
export function connect(settings: Settings = {}): Http {
  const raw = async (method: string, path: string, body?: unknown, options?: Options, again = false, contentType?: string): Promise<Response> => {
    const headers: Record<string, string> = { Accept: 'application/json', ...deviceTime(), ...options?.headers }
    if (body !== undefined) headers['Content-Type'] = contentType ?? 'application/json'
    if (settings.language) headers['Accept-Language'] = settings.language()
    if (settings.token) headers.Authorization = 'Bearer ' + settings.token
    const sent = body === undefined ? undefined : contentType ? body as BodyInit : JSON.stringify(body)
    const request = { method, headers, body: sent, signal: options?.signal, credentials: 'same-origin' as const }
    let answer: Response
    try {
      answer = await (settings.fetch ?? fetch)(BASE + path, request)
    } catch (e) {
      if (options?.signal?.aborted) throw e
      throw new Failed('unreachable', 0, '')
    }
    // 304: what was asked for with If-None-Match hasn't changed, which is an answer, not a failure.
    if (answer.ok || answer.status === 304) return answer
    const said = await answer.json().catch(() => null) as { code?: string; title?: string; detail?: string; fix?: string; field?: string; retryAt?: string; triesLeft?: number } | null
    if (answer.status === 401) settings.signedOut?.()
    // Never asked again: the refusal stands, and the whole app is told.
    noteRefusal(answer.status, said?.code)
    if (answer.status === 403 && said?.code === 'confirm_needed' && !again && settings.confirm && await settings.confirm()) {
      return raw(method, path, options?.renew ? await options.renew() : body, options, true, contentType)
    }
    const wait = Number(answer.headers.get('Retry-After')) || undefined
    const failed = new Failed(said?.code ?? 'unknown', answer.status, said?.detail ?? said?.title ?? '', {
      title: said?.title, detail: said?.detail, field: said?.field, fix: said?.fix, wait, retryAt: said?.retryAt, triesLeft: said?.triesLeft,
      request: answer.headers.get('X-Request-Id') ?? undefined,
    })
    // A report that couldn't be taken isn't reported.
    if (answer.status >= 500 && path !== '/logs/client') faulted?.(failed)
    throw failed
  }
  return {
    raw: (method, path, body, options) => raw(method, path, body, options),
    json: async <T>(method: string, path: string, body?: unknown, options?: Options) => (await raw(method, path, body, options)).json() as Promise<T>,
    none: async (method, path, body, options) => { await raw(method, path, body, options) },
    upload: (method, path, body, contentType, options) => raw(method, path, body, options, false, contentType),
  }
}
