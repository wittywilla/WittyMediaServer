// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the renderer needs from the app around it, and nothing else: who is signed in, the libraries, where pictures
// and files are, what audio is playing. Each app hands its own in (SduiHostProvider and setAddresses): the old shell
// from its state and /api/v1 (shell/sduiHost.tsx), the app from its session and /api/v2 (app/screens). So nothing
// under sdui/ reaches either app's API.

import { createContext, useContext } from 'react'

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
export const media = (path: string) => addresses.media(path)
export const poster = (itemId: string, width: number) => addresses.poster(itemId, width)
export const origin = () => addresses.origin()

const Host = createContext<SduiHost | null>(null)
export const SduiHostProvider = Host.Provider

export function useHost(): SduiHost {
  const h = useContext(Host)
  if (!h) throw new Error('useHost is for what SduiHostProvider draws')
  return h
}
