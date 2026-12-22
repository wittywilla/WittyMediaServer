// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A handle to what the app's one player is sounding through: the player host gives its layer here, so nobody has to go
// looking for the element in the page.

let layer: HTMLElement | null = null

/** The player host's own layer, or null when it holds no player. */
export const setPlayerLayer = (el: HTMLElement | null) => { layer = el }

/** The element the held player plays through, or null. It changes with the title, so ask each time. */
export const playerMedia = (): HTMLMediaElement | null => layer?.querySelector<HTMLMediaElement>('video, audio') ?? null
