// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the app adds to a title's page, as plain rules (title.test.mjs): which of Play on and Watch party the server's
// header lacks and the app offers itself. Pure. Anything not known to be allowed gets nothing.

type Button = { id?: string; action?: { type?: string; screen?: string; item?: string } }

/** The kinds that play and can be sent to another device or watched together. */
const SENDABLE = ['movie', 'disc', 'video', 'episode', 'show', 'album']
const TOGETHER = ['movie', 'disc', 'video', 'episode', 'show']

/** The title the header's main button plays: a show's next episode, an album's first song. */
export const playsOf = (actions: Button[] | undefined): string => actions?.find((b) => b.id === 'play' && b.action?.type === 'play')?.action?.item ?? ''

const offered = (actions: Button[] | undefined, screen: string) => !!actions?.some((b) => b.id === screen || b.action?.screen === screen)

export function addedButtons(kind: string | undefined, actions: Button[] | undefined, may: { playOn?: boolean; party?: boolean }): { plays: string; playOn: boolean; party: boolean } {
  const plays = playsOf(actions)
  return {
    plays,
    playOn: !!plays && may.playOn === true && SENDABLE.includes(kind ?? '') && !offered(actions, 'playOn'),
    party: !!plays && may.party === true && TOGETHER.includes(kind ?? '') && !offered(actions, 'watchParty'),
  }
}

/** A title's number as the other routes take it: a show's header may say "show-5". */
export const plainId = (id: string | undefined): string => {
  const n = (id ?? '').replace(/^show-/, '')
  return /^\d+$/.test(n) ? n : ''
}

/** A link the server passed on from elsewhere is followed only when it is a web address. */
export const webAddress = (url: string | undefined): string => (url && /^https?:\/\//i.test(url) ? url : '')
