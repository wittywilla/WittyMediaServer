// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Carries the generated calls (client.generated.ts) to the server. The sign-in is a cookie no script can read, so
// nothing here knows it; only the moment after signing in has a token, to hand it in for that cookie.

export type Options = {
  signal?: AbortSignal
  /** More request headers, such as If-None-Match. */
  headers?: Record<string, string>
}

export interface Http {
  json<T>(method: string, path: string, body?: unknown, options?: Options): Promise<T>
  none(method: string, path: string, body?: unknown, options?: Options): Promise<void>
  raw(method: string, path: string, body?: unknown, options?: Options): Promise<Response>
  /** Sends bytes as they are, with their content type, such as a picture to keep. */
  upload(method: string, path: string, body: Blob | ArrayBuffer | Uint8Array, contentType: string, options?: Options): Promise<Response>
}

export const BASE = '/api/v2'

/** Why a call failed, in words fit to show. `code` is the contract's word for it, or `unreachable`. */
export class Failed extends Error {
  readonly code: string
  readonly status: number
  /** The part of the request that was wrong, such as `/name`. */
  readonly field?: string
  /** What to do about it, when the server knows. */
  readonly fix?: string
  /** How many seconds to wait before trying again. */
  readonly wait?: number

  constructor(code: string, status: number, message: string, more: { field?: string; fix?: string; wait?: number } = {}) {
    super(message)
    this.name = 'Failed'
    this.code = code
    this.status = status
    this.field = more.field
    this.fix = more.fix
    this.wait = more.wait
  }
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

/** The server this page came from. */
export function connect(settings: Settings = {}): Http {
  const raw = async (method: string, path: string, body?: unknown, options?: Options, again = false, contentType?: string): Promise<Response> => {
    const headers: Record<string, string> = { Accept: 'application/json', ...options?.headers }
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
    const said = await answer.json().catch(() => null) as { code?: string; title?: string; detail?: string; fix?: string; field?: string } | null
    if (answer.status === 401) settings.signedOut?.()
    if (answer.status === 403 && said?.code === 'confirm_needed' && !again && settings.confirm && await settings.confirm()) {
      return raw(method, path, body, options, true, contentType)
    }
    const wait = Number(answer.headers.get('Retry-After')) || undefined
    throw new Failed(said?.code ?? 'unknown', answer.status, said?.detail ?? said?.title ?? '', { field: said?.field, fix: said?.fix, wait })
  }
  return {
    raw: (method, path, body, options) => raw(method, path, body, options),
    json: async <T>(method: string, path: string, body?: unknown, options?: Options) => (await raw(method, path, body, options)).json() as Promise<T>,
    none: async (method, path, body, options) => { await raw(method, path, body, options) },
    upload: (method, path, body, contentType, options) => raw(method, path, body, options, false, contentType),
  }
}
