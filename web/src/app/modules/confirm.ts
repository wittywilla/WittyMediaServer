// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// A module's route that asks for the person's password (x-witty-confirm), as plain rules (confirm.test.mjs). The
// password goes in the request's headers and nowhere else: never in an address, never to the view's frame, never kept.

/** What the person typed, for one request. */
export type Confirm = { password: string; code?: string }

/** The request had no password and needed one: the module wasn't called. */
export const CONFIRM_NEEDED = 'WM4062'

// A header's value is bytes: the UTF-8 of what was typed, a character per byte, so any password arrives as typed.
const bytes = (s: string) => Array.from(new TextEncoder().encode(s), (b) => String.fromCharCode(b)).join('')

export const confirmHeaders = (c: Confirm): Record<string, string> => ({
  'x-wms-confirm-password': bytes(c.password),
  ...(c.code ? { 'x-wms-confirm-code': bytes(c.code.trim()) } : {}),
})

/** A refusal of what was typed (or of how often): the person may try again. Anything else is the route's answer. */
export const triesAgain = (status: number, code: string): boolean =>
  status === 429 || ['WM2011', 'wrong_password', 'code_needed', 'code_wrong', 'too_many_tries'].includes(code)

/** Asks in the app's own dialog, running `send` with what was typed. Null when the person didn't give it. */
export type AskPassword = <T>(words: string | undefined, send: (c: Confirm) => Promise<T>) => Promise<{ value: T } | null>

/**
 * A request that may need the password. With `words` (the view says the route asks) the person is asked first and
 * nothing goes without it. Without, it goes as it is, and is asked for and sent once more only when the server says it
 * needs it. A person who doesn't give it gets `refused()` thrown, and nothing further is sent.
 */
export async function confirmed<T>(
  words: string | undefined, send: (c?: Confirm) => Promise<T>, ask: AskPassword,
  needed: (e: unknown) => boolean, refused: () => unknown,
): Promise<T> {
  if (words === undefined) {
    try { return await send() } catch (e) { if (!needed(e)) throw e }
  }
  const given = await ask<T>(words, send)
  if (!given) throw refused()
  return given.value
}
