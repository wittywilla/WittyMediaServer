// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The video player's controls on a phone or tablet, as the Go version's simple bar drew them: the top line, −10, play
// and +30 large over the middle of the picture, the timeline with the time along the bottom, and Options and full
// screen beside it. Options holds all the rest (OptionsSheet.tsx). Like the computer's bar (VideoChrome.tsx) it keeps
// only what is open; everything that plays, seeks or chooses is the player's. The taps on the picture are the player's
// too: nothing here covers the picture but its own buttons.
import { forwardRef, useEffect, useImperativeHandle, useRef, useState } from 'react'
import { t } from '../../../i18n'
import { IconAudio, IconBolt, IconChapters, IconFull, IconInfo, IconMini, IconPause, IconPlay, IconRemote, IconSettings, IconSubs, IconTag, IconTune } from '../../../icons'
import { useBackCloses } from '../../../ui/Overlay'
import { clock } from '../media'
import { OptionsSheet, type OptionRow } from './OptionsSheet'
import { PlayInfo } from './PlayInfo'
import { PlayerTop } from './PlayerTop'
import { hasChapters, Timeline } from './Timeline'
import type { ChromeHandle, ChromeProps } from './VideoChrome'
import { methodWords } from './words'
import './bar.css'

export type SimpleProps = Omit<ChromeProps, 'muted' | 'volume' | 'onMute' | 'onVolume' | 'onPrev' | 'onNext' | 'scenePicture' | 'barExtra'> & {
  /** Opens the player's speed list; the sheet's row shows the speed it has now. */
  onSpeed?: () => void
  /** Opens the player's quality list. */
  onQuality?: () => void
  /** No full screen button where the browser has none. */
  canFullscreen?: boolean
}

export const SimpleChrome = forwardRef<ChromeHandle, SimpleProps>(function SimpleChrome(p, handle) {
  const [options, setOptions] = useState(false)
  const [info, setInfo] = useState(false)
  const root = useRef<HTMLDivElement | null>(null)
  const opener = useRef<HTMLButtonElement | null>(null)
  useImperativeHandle(handle, () => ({ open: (m) => { if (m !== 'info') setOptions((o) => !o); else if (p.playInfo) { setOptions(false); setInfo((i) => !i) } }, menuOpen: () => options || info }), [options, info, p.playInfo])
  const close = () => { setOptions(false); opener.current?.focus({ preventScroll: true }) }
  // Back closes Options first, and only then leaves the player.
  useBackCloses(options, close, 'player-options')
  const visible = p.shown || options || info
  useEffect(() => {
    if (!visible && (document.activeElement === document.body || root.current?.contains(document.activeElement))) root.current?.closest<HTMLElement>('.ap')?.focus({ preventScroll: true })
  }, [visible])
  // -1 before the first chapter: none is playing.
  const current = p.marks.filter((m) => m.start <= p.now + 0.5).length - 1
  const rows: OptionRow[] = [
    ...(p.onAudio ? [{ key: 'audio', icon: <IconAudio />, label: t('Audio & language'), run: p.onAudio }] : []),
    ...(p.onSubtitles ? [{ key: 'subtitles', icon: <IconSubs />, label: t('Subtitles'), run: p.onSubtitles }] : []),
    ...(p.quality && (p.onQuality ?? p.quality.advanced) ? [{ key: 'quality', icon: <IconTune />, label: t('Quality'), value: p.quality.chip, run: (p.onQuality ?? p.quality.advanced)! }] : []),
    ...(p.speed && p.onSpeed ? [{ key: 'speed', icon: <IconBolt />, label: t('Speed'), value: p.speed.now === 1 ? t('Normal') : `${p.speed.now}×`, run: p.onSpeed }] : []),
    ...(hasChapters(p.marks) ? [{ key: 'chapters', icon: <IconChapters />, label: t('Chapters'), value: p.marks[current]?.name, run: () => {} }] : []),
    ...(p.onBookmarks ? [{ key: 'marks', icon: <IconTag />, label: t('Bookmarks'), run: p.onBookmarks }] : []),
    ...(p.onViewSettings ? [{ key: 'view', icon: <IconSettings />, label: t('Viewing settings'), run: p.onViewSettings }] : []),
    ...(p.playInfo ? [{ key: 'info', icon: <IconInfo />, label: t('How this is playing'), run: () => { setOptions(false); setInfo(true) } }] : []),
    ...(p.onPip ? [{ key: 'pip', icon: <IconMini />, label: t('Picture in picture'), run: p.onPip }] : []),
    ...(p.modules ?? []).map((m) => ({ ...m, key: 'module.' + m.key, icon: m.icon ?? <IconBolt /> })),
  ]
  const canForward = p.duration <= 0 || p.now < p.duration - 1
  return (
    <div ref={root} className={'pb pbs' + (visible ? '' : ' pb-hidden')} inert={!visible}>
      <PlayerTop title={p.title} sub={p.sub} onBack={p.onBack} party={p.party} extra={p.topExtra} onPlayOn={p.onPlayOn} onNextEpisode={p.onNextEpisode} onMini={p.onMini}
        onHow={p.playInfo && methodWords(p.playInfo.method) ? () => setInfo((i) => !i) : undefined} howOpen={info} />
      <div className="pbs-mid" dir="ltr" role="group" aria-label={t('Playback')}>
        <button type="button" className="pbs-step" disabled={p.locked} onClick={() => p.onSeekBy(-10)} aria-label={t('Back {n} seconds', { n: 10 })}><span aria-hidden="true" dir="ltr">−10</span></button>
        <button type="button" className="pbs-play" disabled={p.locked} onClick={p.onToggle} aria-label={p.paused ? t('Play') : t('Pause')}>{p.paused ? <IconPlay /> : <IconPause />}</button>
        <button type="button" className="pbs-step" disabled={p.locked || !canForward} onClick={() => p.onSeekBy(30)} aria-label={t('Forward {n} seconds', { n: 30 })}><span aria-hidden="true" dir="ltr">+30</span></button>
      </div>
      <div className="pb-bottom pbs-bottom">
        {p.seekBar && <Timeline now={p.now} duration={p.duration} buffered={p.buffered} marks={p.marks} showMarks={p.chapterMarks} disabled={p.locked}
          picture={p.framePicture} dragOnly onAim={p.onAim} onSeek={p.onSeek} />}
        <div className="pbs-row-bar">
          <span className="pb-time" dir="ltr" aria-hidden="true">{clock(p.now)}{p.duration > 0 ? ` / ${clock(p.duration)}` : ''}</span>
          <span className="pbs-end">
            {p.onRemote && <button type="button" className="pb-ibtn" aria-pressed={!!p.remoteOn} aria-label="WittyRemote" title={t('Show or hide WittyRemote (R)')} onClick={p.onRemote}><IconRemote /></button>}
            <button ref={opener} type="button" className="pb-ibtn" aria-haspopup="dialog" aria-expanded={options} aria-label={t('Playback settings')} onClick={() => setOptions(true)}><IconSettings /></button>
            {p.canFullscreen !== false && <button type="button" className="pb-ibtn" aria-pressed={p.fullscreen} aria-label={p.fullscreen ? t('Leave full screen') : t('Full screen')} onClick={p.onFullscreen}><IconFull /></button>}
          </span>
        </div>
        {p.locked && p.lockedNote && <p className="pb-note">{p.lockedNote}</p>}
        {info && p.playInfo && <PlayInfo info={p.playInfo} onClose={(refocus) => { setInfo(false); if (refocus) opener.current?.focus({ preventScroll: true }) }} />}
      </div>
      {options && <OptionsSheet rows={rows} marks={p.marks} current={current} onScene={p.onSeek} holdFilm={p.holdFilm} switches={p.switches} picks={p.picks} onClose={close} />}
    </div>
  )
})
