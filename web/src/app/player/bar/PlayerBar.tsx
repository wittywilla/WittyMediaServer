// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The player's bar on a computer, one row in three parts: the time, mute and volume; Prev, −10, the round play button,
// +30 and Next; and the pickers (Audio & language, Subtitles), the size chip that opens Quality, the speed chip,
// Chapters, the remote, More and Full screen. It only draws: what each press does comes from the player.
import { useLayoutEffect, useRef, type CSSProperties, type ReactNode } from 'react'
import { t } from '../../../i18n'
import { IconAudio, IconChapters, IconFull, IconMore, IconMute, IconNext, IconPause, IconPlay, IconPrev, IconRemote, IconSubs, IconVolume } from '../../../icons'
import { clock } from '../media'

export type BarMenu = 'speed' | 'more' | 'quality' | 'chapters'

// What the row gives up, one step at a time, when it has no room: the remote's word, the volume slider (mute stays), the
// other chips' words, the length beside the time, then the buttons that "…" then lists instead (bar.css and
// VideoChrome.tsx go by these names), and last the time.
const STEPS = ['remote-word', 'volume', 'words', 'total', 'remote', 'chapters', 'speed', 'quality', 'subtitles', 'audio', 'jump', 'time']

/** Keeps the bar one row: measures it, and takes steps until it fits. By the row's own width, so text size counts. */
function useOneRow(has: string) {
  const row = useRef<HTMLDivElement | null>(null)
  const fit = () => {
    const el = row.current
    if (!el) return
    const taken: string[] = []
    el.dataset.fit = ''
    for (const step of STEPS) {
      // The remote's word also goes when it alone would push the play button off the middle: the two sides are then unequal.
      const [left, , right] = el.children as unknown as HTMLElement[]
      const lopsided = step === 'remote-word' && right.offsetWidth > left.offsetWidth + 1
      if (el.scrollWidth <= el.clientWidth && !lopsided) break
      taken.push(step)
      el.dataset.fit = taken.join(' ')
    }
  }
  // When what is in the row changes; a change of width, of text size or of the time's length comes through the observer.
  useLayoutEffect(fit, [has])
  useLayoutEffect(() => {
    if (!row.current || typeof ResizeObserver === 'undefined') return
    const seen = new ResizeObserver(fit)
    for (const el of [row.current, ...row.current.children]) seen.observe(el)
    return () => seen.disconnect()
  }, [])
  return row
}

export function PlayerBar(p: {
  now: number; duration: number; paused: boolean
  muted: boolean; volume: number; onMute: () => void; onVolume: (v: number) => void
  onToggle: () => void; onBack: () => void; onForward: () => void; canForward?: boolean
  onPrev?: () => void; onNext?: () => void
  /** No play, pause or seeking for this member of a party. */
  locked?: boolean
  /** The big tile pickers: shown when there is something to choose. */
  onAudio?: () => void; onSubtitles?: () => void
  /** The size chip's word (1080p); none for a stream that plays as it is. */
  quality?: string
  /** No speed: live, or a stream. */
  speed?: number
  chapters?: boolean
  remoteOn?: boolean; onRemote?: () => void
  open: BarMenu | null; onMenu: (m: BarMenu) => void
  fullscreen: boolean; onFullscreen: () => void
  extra?: ReactNode
}) {
  const vol = p.muted ? 0 : p.volume
  const row = useOneRow([!p.onPrev, !p.onNext, !p.onAudio, !p.onSubtitles, p.quality, p.speed, p.chapters, !p.onRemote, !p.extra].join())
  return (
    <div className="pb-ctl" ref={row}>
      <div className="pb-left">
        <span className="pb-time" dir="ltr" aria-hidden="true">{clock(p.now)}{p.duration > 0 && <span className="pb-total">{` / ${clock(p.duration)}`}</span>}</span>
        <button type="button" className="pb-ibtn" onClick={p.onMute} title={t('Mute (M)')} aria-label={t('Mute')} aria-pressed={p.muted}>{vol === 0 ? <IconMute /> : <IconVolume />}</button>
        <input className="pb-vol" type="range" min={0} max={1} step={0.02} value={vol} aria-label={t('Volume')} aria-valuetext={p.muted ? t('Muted') : `${Math.round(p.volume * 100)}%`}
          onChange={(e) => p.onVolume(Number(e.target.value))} onKeyDown={(e) => e.stopPropagation()} style={{ '--pct': vol * 100 + '%' } as CSSProperties} />
      </div>
      <div className="pb-mid" dir="ltr" role="group" aria-label={t('Playback')}>
        {p.onPrev && <button type="button" className="pb-chip" data-k="jump" onClick={p.onPrev} disabled={p.locked} title={t('Previous chapter, or the start')} aria-label={t('Previous')}><IconPrev /><span className="pb-lbl">{t('Prev')}</span></button>}
        <button type="button" className="pb-chip pb-step" onClick={p.onBack} disabled={p.locked} title={t('Back 10 seconds (←)')} aria-label={t('Back 10 seconds')}><span className="pb-lbl pb-always" dir="ltr" aria-hidden="true">−10</span></button>
        <button type="button" className="pb-ibtn pb-play ap-play" onClick={p.onToggle} title={p.paused ? t('Play (Space)') : t('Pause (Space)')} aria-label={p.paused ? t('Play') : t('Pause')}>{p.paused ? <IconPlay /> : <IconPause />}</button>
        <button type="button" className="pb-chip pb-step" onClick={p.onForward} disabled={p.locked || p.canForward === false} title={t('Forward 30 seconds')} aria-label={t('Forward 30 seconds')}><span className="pb-lbl pb-always" dir="ltr" aria-hidden="true">+30</span></button>
        {p.onNext && <button type="button" className="pb-chip" data-k="jump" onClick={p.onNext} disabled={p.locked} title={t('Next chapter, or the next one')} aria-label={t('Next')}><span className="pb-lbl">{t('Next')}</span><IconNext /></button>}
      </div>
      <div className="pb-right">
        {p.extra}
        {p.onAudio && <button type="button" className="pb-chip" data-k="audio" title={t('Audio & language')} aria-label={t('Audio and language')} aria-haspopup="dialog" onClick={p.onAudio}><IconAudio /><span className="pb-lbl">{t('Audio')}</span></button>}
        {p.onSubtitles && <button type="button" className="pb-chip" data-k="subtitles" title={t('Subtitles')} aria-label={t('Subtitles')} aria-haspopup="dialog" onClick={p.onSubtitles}><IconSubs /><span className="pb-lbl">{t('Subtitles')}</span></button>}
        {p.quality && <button type="button" className={'pb-chip pb-num' + (p.open === 'quality' ? ' pb-on' : '')} data-menu="quality" data-k="quality" title={t('Quality (Q)')} aria-label={t('Quality: {quality}', { quality: p.quality })} aria-haspopup="dialog" aria-expanded={p.open === 'quality'} onClick={() => p.onMenu('quality')}><span className="pb-lbl pb-always">{p.quality}</span></button>}
        {p.speed !== undefined && <button type="button" className={'pb-chip pb-num' + (p.open === 'speed' ? ' pb-on' : '')} data-menu="speed" data-k="speed" title={t('Playback speed (< and >)')} aria-label={t('Playback speed {rate} times', { rate: p.speed })} aria-haspopup="menu" aria-expanded={p.open === 'speed'} onClick={() => p.onMenu('speed')}><span className="pb-lbl pb-always" dir="ltr">{p.speed}×</span></button>}
        {p.chapters && <button type="button" className={'pb-chip' + (p.open === 'chapters' ? ' pb-on' : '')} data-menu="chapters" data-k="chapters" title={t('Scenes')} aria-label={t('Chapters')} aria-haspopup="dialog" aria-expanded={p.open === 'chapters'} onClick={() => p.onMenu('chapters')}><IconChapters /><span className="pb-lbl">{t('Chapters')}</span></button>}
        {p.onRemote && <button type="button" className={'pb-chip' + (p.remoteOn ? ' pb-on' : '')} data-k="remote" onClick={p.onRemote} aria-pressed={!!p.remoteOn} aria-label="WittyRemote" title={t('Show or hide WittyRemote (R)')}><IconRemote /><span className="pb-lbl">WittyRemote</span></button>}
        <button type="button" className={'pb-chip' + (p.open === 'more' ? ' pb-on' : '')} data-menu="more" title={t('More')} aria-label={t('More')} aria-haspopup="menu" aria-expanded={p.open === 'more'} onClick={() => p.onMenu('more')}><IconMore /></button>
        <button type="button" className="pb-ibtn" title={t('Full screen (F)')} aria-label={t('Full screen')} aria-pressed={p.fullscreen} onClick={p.onFullscreen}><IconFull /></button>
      </div>
    </div>
  )
}
