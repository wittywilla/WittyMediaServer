// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useRef, useState } from 'react'
import { t } from '../../i18n'
import { IconAngle, IconAudio, IconFull, IconNext, IconPause, IconPlay, IconPrev, IconRemote, IconSubs } from '../../icons'
import { useVideoState } from './hooks'

export type PickKind = 'audio' | 'subtitle' | 'angle' | 'speed'

/** 1:05:09 or 5:09. */
export function fmtTime(sec: number): string {
  const s = Math.max(0, Math.floor(sec || 0))
  const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60), r = s % 60
  const two = (n: number) => String(n).padStart(2, '0')
  return h ? `${h}:${two(m)}:${two(r)}` : `${m}:${two(r)}`
}

type Props = {
  video: React.RefObject<HTMLVideoElement | null>
  duration: number
  chapters: number[]
  /** Names of the chapters, in order; an empty one is unnamed. */
  chapterNames?: string[]
  /** The address of chapter n's (from 1) picture. */
  chapterPic?: (n: number) => string
  onSeek: (sec: number) => void
  onPrev: () => void
  onNext: () => void
  onTogglePlay: () => void
  audio: number
  subtitles: number
  angles: number
  onPick: (k: PickKind) => void
  showSpeed: boolean
  showSeek: boolean
  showChapterMarks: boolean
  remoteOn: boolean
  onRemote: () => void
  onFullscreen: () => void
}

/** The control bar of a disc's film: scenes, play and pause, the timeline with its chapter marks, and the track pickers. */
export function Controls({ video, duration, chapters, chapterNames, chapterPic, onSeek, onPrev, onNext, onTogglePlay, audio, subtitles, angles, onPick, showSpeed, showSeek, showChapterMarks, remoteOn, onRemote, onFullscreen }: Props) {
  const st = useVideoState(video)
  const bar = useRef<HTMLDivElement | null>(null)
  const [aim, setAim] = useState<number | null>(null)
  const [scrubbing, setScrubbing] = useState(false)
  const total = duration || video.current?.duration || 0
  const at = (clientX: number) => {
    const r = bar.current?.getBoundingClientRect()
    return r && r.width ? Math.min(1, Math.max(0, (clientX - r.left) / r.width)) * total : 0
  }
  const scene = (sec: number) => Math.max(0, chapters.filter((c) => c <= sec + 0.5).length)
  // The picture of the scene under the pointer is asked for only once the pointer has rested on it, and one at a time:
  // a new scene replaces the one being loaded.
  const aimed = aim != null && chapters.length > 1 ? scene(aim) : 0
  const [pic, setPic] = useState(0)
  useEffect(() => {
    if (!aimed || !chapterPic) { setPic(0); return }
    const timer = setTimeout(() => setPic(aimed), 250)
    return () => clearTimeout(timer)
  }, [aimed, chapterPic])
  const [bad, setBad] = useState<Set<number>>(() => new Set())
  const aimName = aimed ? chapterNames?.[aimed - 1] : ''
  return (
    <div className="dp-bottom" onClick={(e) => e.stopPropagation()}>
      {showSeek && total > 0 && (
        <div className="dp-seek-row">
          <span className="dp-time">{fmtTime(st.time)}</span>
          <div ref={bar} className={'dp-seek' + (scrubbing ? ' scrubbing' : '')} role="slider" tabIndex={0} aria-label={t('Seek')}
            aria-valuemin={0} aria-valuemax={Math.round(total)} aria-valuenow={Math.round(st.time)} aria-valuetext={fmtTime(st.time)}
            onPointerDown={(e) => { e.currentTarget.setPointerCapture(e.pointerId); setScrubbing(true); setAim(at(e.clientX)) }}
            onPointerMove={(e) => { if (scrubbing || e.pointerType === 'mouse') setAim(at(e.clientX)) }}
            onPointerUp={(e) => { if (scrubbing) onSeek(at(e.clientX)); setScrubbing(false) }}
            onPointerLeave={() => { if (!scrubbing) setAim(null) }}
            onPointerCancel={() => { setScrubbing(false); setAim(null) }}
            onKeyDown={(e) => {
              // The arrows seek on the timeline itself: the player's own keys must not hear them as well.
              const step = e.key === 'ArrowRight' ? 10 : e.key === 'ArrowLeft' ? -10 : 0
              if (!step) return
              e.preventDefault(); e.stopPropagation()
              onSeek(Math.min(total, Math.max(0, (video.current?.currentTime || 0) + step)))
            }}>
            <div className="dp-seek-buf" style={{ width: `${Math.min(100, (st.buffered / total) * 100)}%` }} />
            <div className="dp-seek-pos" style={{ width: `${Math.min(100, ((scrubbing && aim != null ? aim : st.time) / total) * 100)}%` }} />
            {showChapterMarks && chapters.slice(1).map((c) => <span key={c} className="dp-mark" style={{ left: `${(c / total) * 100}%` }} aria-hidden="true" />)}
            {aim != null && (
              <span className="dp-aim" style={{ left: `${(aim / total) * 100}%` }}>
                {pic > 0 && pic === aimed && chapterPic && !bad.has(pic) && (
                  <img className="dp-aim-pic" src={chapterPic(pic)} alt="" onError={() => setBad((b) => new Set(b).add(pic))} />
                )}
                {aimName ? `${aimName} · ` : ''}{fmtTime(aim)}{aimed ? ` · ${t('Scene {n}', { n: aimed })}` : ''}
              </span>
            )}
          </div>
          <span className="dp-time">{fmtTime(total)}</span>
        </div>
      )}
      <div className="dp-ctl">
        <div className="dp-ctl-left">
          <button type="button" className="dp-ibtn" onClick={onPrev} title={t('Previous chapter')} aria-label={t('Previous chapter')}><IconPrev /></button>
          <button type="button" className="dp-ibtn big" onClick={onTogglePlay} title={st.playing ? t('Pause (space)') : t('Play (space)')} aria-label={st.playing ? t('Pause') : t('Play')}>{st.playing ? <IconPause /> : <IconPlay />}</button>
          <button type="button" className="dp-ibtn" onClick={onNext} title={t('Next chapter')} aria-label={t('Next chapter')}><IconNext /></button>
          {!showSeek && <span className="dp-time">{fmtTime(st.time)}</span>}
        </div>
        <div className="dp-ctl-right">
          {audio > 1 && <button type="button" className="dp-ibtn" onClick={() => onPick('audio')} title={t('Audio & language (a)')} aria-label={t('Audio & language')} aria-haspopup="dialog"><IconAudio /></button>}
          {subtitles > 0 && <button type="button" className="dp-ibtn" onClick={() => onPick('subtitle')} title={t('Subtitles (s)')} aria-label={t('Subtitles')} aria-haspopup="dialog"><IconSubs /></button>}
          {angles > 1 && <button type="button" className="dp-ibtn" onClick={() => onPick('angle')} title={t('Video version (camera angle)')} aria-label={t('Video version (camera angle)')} aria-haspopup="dialog"><IconAngle /></button>}
          {showSpeed && <button type="button" className="dp-btn sm" onClick={() => onPick('speed')} aria-haspopup="dialog">{t('Speed')}</button>}
          <button type="button" className={'dp-btn sm remote-toggle' + (remoteOn ? ' primary' : '')} onClick={onRemote} aria-pressed={remoteOn} title={t('Show or hide the on-screen remote (r)')}><IconRemote /> <span>{t('Remote')}</span></button>
          <button type="button" className="dp-ibtn" onClick={onFullscreen} title={t('Full screen (f)')} aria-label={t('Full screen')}><IconFull /></button>
        </div>
      </div>
    </div>
  )
}
