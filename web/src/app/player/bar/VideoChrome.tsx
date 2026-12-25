// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The video player's controls on a computer, as one piece for the player to draw over the picture: the top line, the
// timeline, the bar, and the small menus the bar opens (speed, More, Quality, Scenes). It keeps only which menu is
// open; everything that plays, seeks or chooses is the player's, given here as state and handlers.
import { forwardRef, useEffect, useImperativeHandle, useRef, useState, type ReactNode } from 'react'
import { t } from '../../../i18n'
import type { HoldFilm } from '../../../player/useScenesPause'
import { IconAudio, IconBolt, IconChapters, IconInfo, IconMini, IconNext, IconPrev, IconRemote, IconSettings, IconSubs, IconTag, IconTune } from '../../../icons'
import type { Where } from '../quality'
import { MoreMenu, SpeedMenu, type MorePick, type MoreRow, type MoreSwitch } from './MoreMenu'
import { PlayerBar, type BarMenu } from './PlayerBar'
import { PlayInfo, type PlayInfoData } from './PlayInfo'
import { PlayerTop } from './PlayerTop'
import { QualityMenu } from './QualityMenu'
import { ScenePanel } from './ScenePanel'
import { ShortcutHelp } from './ShortcutHelp'
import { hasChapters, Timeline, type Mark } from './Timeline'
import { methodWords, type QualityRow } from './words'
import './bar.css'

export type ChromeHandle = { open: (m: BarMenu | 'help' | 'info') => void; menuOpen: () => boolean }

export type ChromeProps = {
  /** Shown, or hidden after a while of playing. A menu that is open keeps them shown. */
  shown: boolean
  // ---- the top
  title: string; sub: string[]
  onBack: () => void; party?: ReactNode; topExtra?: ReactNode
  onPlayOn?: () => void; onNextEpisode?: () => void; onMini?: () => void
  // ---- the timeline
  now: number; duration: number; buffered: number; marks: Mark[]
  seekBar: boolean; chapterMarks: boolean
  /** A party member who may not seek, play or pause. */
  locked?: boolean; lockedNote?: string
  framePicture?: string; onAim?: (seconds: number | null) => void
  onSeek: (seconds: number) => void
  scenePicture?: (i: number) => string | undefined
  /** For the scenes panel: see useScenesPause. */
  holdFilm?: HoldFilm
  // ---- the bar
  paused: boolean; onToggle: () => void; onSeekBy: (seconds: number) => void
  muted: boolean; volume: number; onMute: () => void; onVolume: (v: number) => void
  onPrev?: () => void; onNext?: () => void
  onAudio?: () => void; onSubtitles?: () => void
  quality?: { chip: string; rows: QualityRow[]; where: Where; pick: (value: string) => void; advanced?: () => void }
  speed?: { now: number; all: number[]; pick: (x: number) => void }
  remoteOn?: boolean; onRemote?: () => void
  fullscreen: boolean; onFullscreen: () => void
  barExtra?: ReactNode
  /** A panel of the player's own (InfoPanel), drawn in the bar's box where the menus are; it keeps the bar shown. */
  panel?: ReactNode
  // ---- More
  onViewSettings?: () => void
  /** The playback answer, for How this is playing (the chip under the title, key I, More). */
  playInfo?: PlayInfoData | null
  onPip?: () => void
  onBookmarks?: () => void
  switches?: MoreSwitch[]; picks?: MorePick[]; modules?: MoreRow[]
}

export const VideoChrome = forwardRef<ChromeHandle, ChromeProps>(function VideoChrome(p, handle) {
  const [pop, setPop] = useState<BarMenu | 'info' | null>(null)
  const [help, setHelp] = useState(false)
  const root = useRef<HTMLDivElement | null>(null)
  // What had the focus when a key (I) opened How this is playing: closing it by a key gives the focus back there, not
  // to the line under the title, which only a press on that line should get it back.
  const before = useRef<HTMLElement | null>(null)
  const back = () => {
    const to = before.current
    before.current = null
    const ok = to?.isConnected && !to.closest('[inert]') ? to : root.current?.closest<HTMLElement>('.ap')
    ok?.focus({ preventScroll: true })
  }
  useImperativeHandle(handle, () => ({
    open: (m) => {
      if (m === 'help') setHelp((h) => !h)
      else if ((m !== 'quality' || p.quality) && (m !== 'info' || p.playInfo)) {
        if (m === 'info' && pop !== 'info') before.current = document.activeElement instanceof HTMLElement && document.activeElement !== document.body ? document.activeElement : root.current?.closest<HTMLElement>('.ap') ?? null
        // The same key again closes it, and the focus goes back as well.
        if (m === 'info' && pop === 'info' && before.current) { setPop(null); back(); return }
        if (m !== 'info') before.current = null
        setPop((was) => (was === m ? null : m))
      }
    },
    menuOpen: () => pop !== null || help || !!p.panel,
  }), [pop, help, p.panel, p.quality, p.playInfo])
  // A menu closed by a key hands the focus back to the button that opened it.
  const close = (refocus: boolean) => {
    const opener = pop ? root.current?.querySelector<HTMLElement>(`[data-menu="${pop}"]`) : null
    const byKey = pop === 'info' && !!before.current
    setPop(null)
    // A button the narrow bar has no room for: "…" listed it, so "…" takes the focus back.
    const to = opener && !opener.getClientRects().length ? root.current?.querySelector<HTMLElement>('[data-menu="more"]') : opener
    if (refocus && byKey) back()
    else { before.current = null; if (refocus) to?.focus({ preventScroll: true }) }
  }
  const then = (f?: () => void) => () => { setPop(null); f?.() }
  // -1 before the first chapter: none is playing.
  const current = p.marks.filter((m) => m.start <= p.now + 0.5).length - 1
  const rows: MoreRow[] = [
    // The bar's own buttons, for a bar too narrow to show them.
    ...(p.onPrev ? [{ key: 'prev', fit: 'jump', icon: <IconPrev />, label: t('Previous'), disabled: p.locked, run: then(p.onPrev) }] : []),
    ...(p.onNext ? [{ key: 'next', fit: 'jump', icon: <IconNext />, label: t('Next'), disabled: p.locked, run: then(p.onNext) }] : []),
    ...(p.onAudio ? [{ key: 'audio', fit: 'audio', icon: <IconAudio />, label: t('Audio & language'), run: then(p.onAudio) }] : []),
    ...(p.onSubtitles ? [{ key: 'subtitles', fit: 'subtitles', icon: <IconSubs />, label: t('Subtitles'), run: then(p.onSubtitles) }] : []),
    ...(p.quality ? [{ key: 'quality', fit: 'quality', icon: <IconTune />, label: t('Quality'), value: p.quality.chip, run: () => setPop('quality') }] : []),
    ...(p.speed ? [{ key: 'speed', fit: 'speed', icon: <IconBolt />, label: t('Speed'), value: `${p.speed.now}×`, run: () => setPop('speed') }] : []),
    ...(hasChapters(p.marks) ? [{ key: 'chapters', fit: 'chapters', icon: <IconChapters />, label: t('Chapters'), run: () => setPop('chapters') }] : []),
    ...(p.onRemote ? [{ key: 'remote', fit: 'remote', icon: <IconRemote />, label: 'WittyRemote', run: then(p.onRemote) }] : []),
    ...(p.onViewSettings ? [{ key: 'view', icon: <IconSettings />, label: t('Viewing settings'), run: then(p.onViewSettings) }] : []),
    ...(p.playInfo ? [{ key: 'info', icon: <IconInfo />, label: t('How this is playing'), run: () => { before.current = null; setPop('info') } }] : []),
    ...(p.onPip ? [{ key: 'pip', icon: <IconMini />, label: t('Picture in picture'), run: then(p.onPip) }] : []),
    { key: 'keys', icon: <span className="pb-kbd">?</span>, label: t('Keyboard shortcuts'), run: then(() => setHelp(true)) },
    ...(p.onBookmarks ? [{ key: 'marks', icon: <IconTag />, label: t('Bookmarks'), run: then(p.onBookmarks) }] : []),
  ]
  const visible = p.shown || pop !== null || !!p.panel
  // Hidden, nothing in it can hold the focus: the picture takes it, so the player's keys go on working.
  useEffect(() => {
    if (!visible && (document.activeElement === document.body || root.current?.contains(document.activeElement))) root.current?.closest<HTMLElement>('.ap')?.focus({ preventScroll: true })
  }, [visible])
  return (
    <div ref={root} className={'pb' + (visible ? '' : ' pb-hidden')} inert={!visible}>
      <PlayerTop title={p.title} sub={p.sub} onBack={p.onBack} party={p.party} extra={p.topExtra} onPlayOn={p.onPlayOn} onNextEpisode={p.onNextEpisode} onMini={p.onMini}
        onHow={p.playInfo && methodWords(p.playInfo.method) ? () => { before.current = null; setPop(pop === 'info' ? null : 'info') } : undefined} howOpen={pop === 'info'} />
      <div className="pb-bottom">
        {p.seekBar && <Timeline now={p.now} duration={p.duration} buffered={p.buffered} marks={p.marks} showMarks={p.chapterMarks} disabled={p.locked}
          picture={p.framePicture} onAim={p.onAim} onSeek={p.onSeek} />}
        <PlayerBar now={p.now} duration={p.duration} paused={p.paused} muted={p.muted} volume={p.volume} onMute={p.onMute} onVolume={p.onVolume}
          onToggle={p.onToggle} onBack={() => p.onSeekBy(-10)} onForward={() => p.onSeekBy(30)} canForward={p.duration <= 0 || p.now < p.duration - 1} locked={p.locked}
          onPrev={p.onPrev} onNext={p.onNext} onAudio={p.onAudio} onSubtitles={p.onSubtitles}
          quality={p.quality?.chip} speed={p.speed?.now} chapters={hasChapters(p.marks)} remoteOn={p.remoteOn} onRemote={p.onRemote}
          open={pop === 'info' ? null : pop} onMenu={(m) => setPop(pop === m ? null : m)} fullscreen={p.fullscreen} onFullscreen={p.onFullscreen} extra={p.barExtra} />
        {p.locked && p.lockedNote && <p className="pb-note">{p.lockedNote}</p>}
        {pop === 'speed' && p.speed && <SpeedMenu speeds={p.speed.all} now={p.speed.now} onPick={(x) => { p.speed!.pick(x); close(true) }} onClose={close} />}
        {pop === 'quality' && p.quality && <QualityMenu rows={p.quality.rows} where={p.quality.where} onPick={(v) => { p.quality!.pick(v); close(true) }} onAdvanced={p.quality.advanced && then(p.quality.advanced)} onClose={close} />}
        {pop === 'more' && <MoreMenu rows={rows} switches={p.switches} picks={p.picks} modules={p.modules?.map((m) => ({ ...m, icon: m.icon ?? <IconBolt />, run: then(m.run) }))} onClose={close} />}
        {pop === 'info' && p.playInfo && <PlayInfo info={p.playInfo} onClose={close} />}
        {pop === null && p.panel}
        {pop === 'chapters' && <ScenePanel marks={p.marks} current={current} picture={p.scenePicture} hold={p.holdFilm} onPick={(s) => { p.onSeek(s); close(true) }} onClose={close} />}
      </div>
      {help && <ShortcutHelp remote={!!p.onRemote} onClose={() => { setHelp(false); root.current?.closest<HTMLElement>('.ap')?.focus({ preventScroll: true }) }} />}
    </div>
  )
})
