// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// WittyRemote in the video player: the same remote a disc gets (player/disc/Remote.tsx), with the keys that mean
// something for a film or an episode wired to the player, and the rest greyed out with the line that says why
// (player/remoteKeys.ts). It floats on a computer, is a sheet along the bottom on a phone, a short window or a
// television, and a strip above or below the timeline when Viewing settings, Remote style, says so.
import { RemoteBar, RemoteFloat, RemoteSheet } from '../../../player/disc/Remote'
import { useSheetLayout } from '../../../player/disc/hooks'
import { barAllowed, keyWorks, remoteNote, remoteRule, videoForm, type RemoteKey, type RemoteState } from '../../../player/remoteKeys'
import type { ViewPrefs } from '../../../player/viewPrefs'

/** The old remote's steps: back ten seconds, on thirty. */
const REW_S = 10, FF_S = 30

type Props = {
  /** What plays: a film copied from a disc gets that disc's remote (its `discSource`). */
  item: object | null
  paused: boolean
  /** How many sound tracks, subtitle tracks and chapters there are to choose from. */
  audio: number; subtitles: number; chapters: number
  /** There is something after this (a chapter, or the next episode). */
  canNext: boolean
  toggle: () => void
  seekBy: (seconds: number) => void
  prevChapter: () => void
  nextChapter: () => void
  /** To chapter n, counted from 1: the digits of a disc's copy. */
  toChapter?: (n: number) => void
  setPicker: (which: 'audio' | 'subtitle') => void
  /** Stop and close the player. */
  close: () => void
  /** Put the remote away. */
  onClose: () => void
  style?: ViewPrefs['remoteStyle']
}

export function VideoRemote(p: Props) {
  const sheet = useSheetLayout()
  const form = videoForm((p.item ?? {}) as { discSource?: string })
  const state: RemoteState = { audio: p.audio, subtitles: p.subtitles, chapters: p.chapters }
  const enabled = (k: RemoteKey) => {
    if (!keyWorks(form, k, state)) return false
    if (k === 'prev') return p.chapters > 1
    if (k === 'next') return p.canNext
    if (k.startsWith('digit')) return !!p.toChapter
    return true
  }
  const onKey = (k: RemoteKey) => {
    if (!enabled(k)) return
    switch (k) {
      case 'play': if (p.paused) p.toggle(); break
      case 'pause': if (!p.paused) p.toggle(); break
      case 'rew': p.seekBy(-REW_S); break
      case 'ff': p.seekBy(FF_S); break
      case 'prev': p.prevChapter(); break
      case 'next': p.nextChapter(); break
      case 'audio': p.setPicker('audio'); break
      case 'subtitle': p.setPicker('subtitle'); break
      case 'stop': case 'eject': p.close(); break
      default: if (k.startsWith('digit')) p.toChapter?.(Number(k.slice(5)))
    }
  }
  // Why the disc's keys are greyed out: the copy's own line, else the catalogue's rule for ordinary videos.
  const note = remoteNote(form, state) || remoteRule()
  if (sheet) return <RemoteSheet onKey={onKey} enabled={enabled} onClose={p.onClose} form={form} note={note} />
  if ((p.style === 'bar' || p.style === 'barBelow') && barAllowed()) {
    return <div className="dp-remote remote-strip"><RemoteBar below={p.style === 'barBelow'} onKey={onKey} enabled={enabled} note={note} form={form} /></div>
  }
  return <RemoteFloat onKey={onKey} enabled={enabled} onClose={p.onClose} form={form} note={note} />
}
