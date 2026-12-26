// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The control bar of a disc's film: the film player's own bar (app/player/bar), given what a disc has. What a disc has
// more of, camera angles and its menus, is under More.
import { useEffect, useMemo, useRef, useState } from 'react'
import { MoreMenu, SpeedMenu, type MoreRow } from '../../app/player/bar/MoreMenu'
import { PlayerBar, type BarMenu } from '../../app/player/bar/PlayerBar'
import { ScenePanel } from '../../app/player/bar/ScenePanel'
import { Timeline, type Mark } from '../../app/player/bar/Timeline'
import '../../app/player/bar/bar.css'
import { t } from '../../i18n'
import { IconAngle, IconMenu, IconMini, IconAudio } from '../../icons'
import { useVideoState } from './hooks'
import type { HoldFilm } from '../useScenesPause'

export type PickKind = 'audio' | 'subtitle' | 'angle' | 'mix' | 'pip'

type Props = {
  video: React.RefObject<HTMLVideoElement | null>
  duration: number
  /** Where the chapters start, in seconds. */
  chapters: number[]
  /** Names of the chapters, in order; an empty one is unnamed. */
  chapterNames?: string[]
  /** The address of chapter n's (from 1) picture. */
  chapterPic?: (n: number) => string
  onSeek: (sec: number) => void
  holdFilm: HoldFilm
  onPrev: () => void
  onNext: () => void
  onTogglePlay: () => void
  /** The disc allows no moving in time here, or no going to another chapter. */
  seekLocked: boolean
  skipLocked: boolean
  onVolume: (volume: number, muted: boolean) => void
  audio: number
  subtitles: number
  angles: number
  /** A Blu-ray's second sounds and second pictures here. */
  mixes: number
  pips: number
  onPick: (k: PickKind) => void
  /** None where the disc allows no other speed. */
  speed?: { now: number; all: number[]; pick: (x: number) => void }
  showSeek: boolean
  showChapterMarks: boolean
  remoteOn: boolean
  onRemote: () => void
  onTitleMenu: () => void
  onFullscreen: () => void
}

/** How loud the film is, as the element itself says: the volume keys and another device's remote change it too. */
export function useVolume(video: React.RefObject<HTMLVideoElement | null>) {
  const [loud, setLoud] = useState({ volume: 1, muted: false })
  useEffect(() => {
    const v = video.current
    if (!v) return
    const read = () => setLoud({ volume: v.volume, muted: v.muted })
    read()
    v.addEventListener('volumechange', read)
    return () => v.removeEventListener('volumechange', read)
  }, [video])
  return loud
}

export function useFullscreen() {
  const [on, setOn] = useState(() => !!document.fullscreenElement)
  useEffect(() => {
    const read = () => setOn(!!document.fullscreenElement)
    document.addEventListener('fullscreenchange', read)
    return () => document.removeEventListener('fullscreenchange', read)
  }, [])
  return on
}

export function Controls(p: Props) {
  const { chapters, chapterNames, chapterPic } = p
  const st = useVideoState(p.video)
  const loud = useVolume(p.video)
  const fullscreen = useFullscreen()
  const root = useRef<HTMLDivElement | null>(null)
  const [pop, setPop] = useState<BarMenu | null>(null)
  const total = p.duration || p.video.current?.duration || 0
  const length = Number.isFinite(total) ? total : 0
  const marks: Mark[] = useMemo(() => chapters.map((start, i) => {
    const scene = t('Scene {n}', { n: i + 1 })
    return { start, name: chapterNames?.[i] ? `${chapterNames[i]} · ${scene}` : scene }
  }), [chapters, chapterNames])
  const sceneAt = (sec: number) => marks.filter((m) => m.start <= sec + 0.5).length
  // The picture of the scene under the pointer is asked for only once the pointer has rested on it, and one at a time:
  // a new scene replaces the one being loaded.
  const [aimed, setAimed] = useState(0)
  const [pic, setPic] = useState(0)
  const [bad, setBad] = useState<Set<string>>(() => new Set())
  useEffect(() => {
    setPic(0)
    if (!aimed || !chapterPic) return
    const src = chapterPic(aimed)
    if (bad.has(src)) return
    let gone = false
    const timer = setTimeout(() => {
      const img = new Image()
      img.onload = () => { if (!gone) setPic(aimed) }
      img.onerror = () => setBad((b) => new Set(b).add(src))
      img.src = src
    }, 250)
    return () => { gone = true; clearTimeout(timer) }
    // The address is made anew on every draw; the scene says when it changes.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [aimed])

  // A menu closed by a key hands the focus back to the button that opened it.
  const close = (refocus: boolean) => {
    const opener = pop ? root.current?.querySelector<HTMLElement>(`[data-menu="${pop}"]`) : null
    setPop(null)
    if (refocus) opener?.focus({ preventScroll: true })
  }
  const then = (f: () => void) => () => { setPop(null); f() }
  const rows: MoreRow[] = [
    ...(p.mixes > 0 ? [{ key: 'mix', icon: <IconAudio />, label: t('Second sound'), run: then(() => p.onPick('mix')) }] : []),
    ...(p.pips > 0 ? [{ key: 'pip', icon: <IconMini />, label: t('Picture in picture'), run: then(() => p.onPick('pip')) }] : []),
    ...(p.angles > 1 ? [{ key: 'angle', icon: <IconAngle />, label: t('Video version (camera angle)'), run: then(() => p.onPick('angle')) }] : []),
    { key: 'title', icon: <IconMenu />, label: t('Title menu'), run: then(p.onTitleMenu) },
  ]
  const by = (sec: number) => p.onSeek(Math.min(length || Infinity, Math.max(0, (p.video.current?.currentTime ?? st.time) + sec)))
  return (
    <div className="dp-bottom pb" ref={root} onClick={(e) => e.stopPropagation()} onDoubleClick={(e) => e.stopPropagation()}>
      <div className="pb-bottom">
        {p.showSeek && length > 0 && (
          <Timeline now={st.time} duration={length} buffered={st.buffered} marks={marks} showMarks={p.showChapterMarks} disabled={p.seekLocked}
            picture={pic > 0 && pic === aimed && chapterPic ? chapterPic(pic) : undefined}
            onAim={(sec) => setAimed(sec == null || marks.length < 2 ? 0 : sceneAt(sec))} onSeek={p.onSeek} />
        )}
        <PlayerBar now={st.time} duration={p.showSeek ? length : 0} paused={!st.playing}
          muted={loud.muted} volume={loud.volume} onMute={() => p.onVolume(loud.volume || 1, !loud.muted && loud.volume > 0)} onVolume={(v) => p.onVolume(v, false)}
          onToggle={p.onTogglePlay} onBack={() => by(-10)} onForward={() => by(30)} canForward={length <= 0 || st.time < length - 1}
          onPrev={p.skipLocked ? undefined : p.onPrev} onNext={p.skipLocked ? undefined : p.onNext} locked={p.seekLocked && p.skipLocked}
          onAudio={p.audio > 1 ? () => p.onPick('audio') : undefined} onSubtitles={p.subtitles > 0 ? () => p.onPick('subtitle') : undefined}
          speed={p.speed?.now} chapters={p.showSeek && !p.seekLocked && marks.length > 1} remoteOn={p.remoteOn} onRemote={p.onRemote}
          open={pop} onMenu={(m) => setPop(pop === m ? null : m)} fullscreen={fullscreen} onFullscreen={p.onFullscreen} />
        {pop === 'speed' && p.speed && <SpeedMenu speeds={p.speed.all} now={p.speed.now} onPick={(x) => { p.speed!.pick(x); close(true) }} onClose={close} />}
        {pop === 'more' && <MoreMenu rows={rows} onClose={close} />}
        {pop === 'chapters' && <ScenePanel marks={marks} current={Math.max(0, sceneAt(st.time) - 1)} picture={chapterPic && ((i) => chapterPic(i + 1))} hold={p.holdFilm} onPick={(s) => { p.onSeek(s); close(true) }} onClose={close} />}
      </div>
    </div>
  )
}
