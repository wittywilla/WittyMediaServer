// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Someone pressed Cards or Playlist above a show's episodes. The profile's choice is kept with the page (personal
// view, client.putView); an administrator's is also kept for the show, for everyone (DetailExtras.tsx).

export type EpisodeView = 'cards' | 'list'
const choosers = new Set<(show: string, v: EpisodeView) => void>()
export const chooseEpisodeView = (show: string, v: EpisodeView) => choosers.forEach((c) => c(show, v))
export const onEpisodeViewChosen = (c: (show: string, v: EpisodeView) => void) => { choosers.add(c); return () => { choosers.delete(c) } }
