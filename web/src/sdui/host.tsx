// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the renderer needs from the app around it, and nothing else: who is signed in, the libraries, where pictures
// and files are, what audio is playing. Each app hands its own in (SduiHostProvider and setAddresses): the old shell
// from its state and /api/v1 (shell/sduiHost.tsx), the app from its session and /api/v2 (app/screens). So nothing
// under sdui/ reaches either app's API.

import { createContext, useContext, type ComponentType, type ReactNode } from 'react'
import type { Document, NodeOf } from './screens'

export type HostUser = { id: string; name: string; admin: boolean }
export type HostLibrary = { id: string; name: string; type: string; console?: string }

export interface SduiHost {
  user: HostUser | null
  libraries: HostLibrary[]
  /** Changes with the server and with who is signed in to it. */
  who: string
  audio: { current: { id: string | number } | null; playing: boolean }
}

// Addresses don't change while a page is drawn, so they are plain functions the app sets once (setAddresses), for the
// many places that draw a picture outside a component's hooks.
export type Addresses = {
  /** An address on the server for a picture or a file, with what the page needs to open it. */
  media: (path: string) => string
  /** A cover for an item, when the card sent none fit for a case. */
  poster: (itemId: string, width: number) => string
  /** The server's own address, for addresses to share. */
  origin: () => string
}
let addresses: Addresses = { media: (p) => p, poster: () => '', origin: () => window.location.origin }
export function setAddresses(a: Addresses) { addresses = a }
// A title's picture keeps its address when it is changed, and a browser that has drawn an address doesn't ask for it again.
// What follows the # is never sent: it only makes the address another one, which the server is asked about once.
let changes = 0
export const asOfNow = (url: string) => (changes && url ? url.split('#')[0] + '#' + changes : url)
export const media = (path: string) => asOfNow(addresses.media(path))
/** A title's picture was changed: those on the page are asked for again, and later ones too. */
export function picturesChanged() {
  changes++
  for (const img of document.images) if (/\/api\/v2\/(pictures\/\d+-|music\/artists\/\d+\/photo)/.test(img.src)) img.src = asOfNow(img.src)
}
export const poster = (itemId: string, width: number) => addresses.poster(itemId, width)
export const origin = () => addresses.origin()

// What an app may draw in places of a page that the renderer leaves to it (setSlots). An app without one draws nothing
// there; a native view without one draws what the server sent inside it. Each is loaded only when a page needs it.
export type Slots = {
  /** Beside and below a detail page's header: the old shell's tools and extra rows. */
  detailExtras?: ComponentType<{ place: 'tools' | 'below'; header: NodeOf<'DetailHeader'>; doc: Document }>
  /** A module's own view (NativeView's `view`, as <module>.<name>), with what the page opens it with. `inert`: the page
   * is only being arranged. */
  moduleView?: ComponentType<{ view: string; params: Record<string, unknown>; inert: boolean }>
  /** A short looping video behind a title's or an album's header. */
  titleCanvas?: ComponentType<{ itemId: number | undefined }>
  albumCanvas?: ComponentType<{ trackIds: number[] }>
  /** A live stream of this server's in a guide's preview box (TimeGrid); without it, or where it can't play, the picture stays. */
  livePreview?: ComponentType<{ url: string; muted: boolean; title: string }>
  /** What the app can do with songs beside playing them, as a hook: hearts, stations, another device. */
  useSongs?: (of: { music: boolean; library: string }) => SongTools
  /** A page's title where it is shown among the app's settings. */
  pageHead?: ComponentType<{ title: string }>
}
/** `liked` is null until it is known, or where songs have no hearts here. */
export type SongTools = {
  liked: ReadonlySet<string> | null
  like: (ids: string[], on: boolean) => void
  shuffle: (ids: string[]) => void
  station: (id: string) => void
  /** Only where this profile may play on other devices. */
  playOn?: (id: string, title: string) => void
  /** Only where this profile may have songs made ready for karaoke. */
  prepare?: (id: string) => void
  /** Only where this profile may keep lists of its own. */
  addTo?: (id: string) => void
  /** Only for administrators: the editor for a song's words and their times. */
  lyrics?: (id: string, title: string) => void
  /** Only for administrators: the editor for a song's details and picture. */
  edit?: (id: string) => void
  /** A whole album, artist or playlist, after what plays now. */
  playNext?: (id: string) => void
  /** What the app has open over the list, such as the choice of playlist. */
  dialog?: ReactNode
}
let slots: Slots = {}
export function setSlots(s: Slots) { slots = s }
export const slot = <K extends keyof Slots>(k: K): Slots[K] => slots[k]

// Without an app around it (a test drawing one part), the renderer draws for nobody signed in, with no libraries.
const NOBODY: SduiHost = { user: null, libraries: [], who: '', audio: { current: null, playing: false } }
const Host = createContext<SduiHost>(NOBODY)
export const SduiHostProvider = Host.Provider

export const useHost = (): SduiHost => useContext(Host)
