// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The mini player's controls: the docked form of the video player (MediaPlayer.tsx, `view.docked`), the small picture
// that stays in the corner while the viewer browses. As the old player had it (its MiniBar): a thin line for how far
// through, the title on one line (a press on it goes back to the full player), then back ten seconds, play or pause,
// the next episode where there is one, WittyRemote, Full player, and Stop, always last. Shown on hover, on focus,
// and always where there is no hover (touch). It sits in the corner and is not dragged, as the old one was not.
import { IconClose, IconExpand, IconNext, IconPause, IconPlay, IconRemote } from '../../../icons'
import { t } from '../../../i18n'

/** The old mini player's step back, the remote's too. */
const BACK_S = 10

type Props = {
  title: string
  /** The title's own place and length in seconds (never the element's raw clock). */
  now: number
  duration: number
  paused: boolean
  /** A watch party waits for a press before it may play: the play button says so. */
  needsPress?: boolean
  /** Only the party's host steers: no stepping from here. */
  locked?: boolean
  onToggle: () => void
  onSeekBy: (seconds: number) => void
  onNextEpisode?: () => void
  remoteOn: boolean
  onRemote: () => void
  onExpand: () => void
  onClose: () => void
}

export function MiniChrome(p: Props) {
  const playWord = p.needsPress ? t('Press to watch along') : p.paused ? t('Play') : t('Pause')
  const part = p.duration > 0 ? Math.max(0, Math.min(100, (p.now / p.duration) * 100)) : 0
  return (
    <div className="pbm" onDoubleClick={(e) => e.stopPropagation()}>
      <div className="pbm-over">
        {/* A mouse's shortcut; the Full player button does the same for a keyboard and a remote. */}
        <div className="pbm-title" title={p.title} onClick={p.onExpand}>{p.title}</div> {/* design-ok: the Full player button is the keyboard’s way */}
        <div className="pbm-btns">
          {!p.locked && <button type="button" className="pbm-btn pbm-step" onClick={() => p.onSeekBy(-BACK_S)} title={t('Back 10 seconds')} aria-label={t('Back 10 seconds')}><span aria-hidden="true">−10</span></button>}
          <button type="button" className="pbm-btn pbm-play" onClick={p.onToggle} title={playWord} aria-label={playWord}>{p.paused ? <IconPlay /> : <IconPause />}</button>
          {p.onNextEpisode && !p.locked && <button type="button" className="pbm-btn pbm-next" onClick={p.onNextEpisode} title={t('Next episode')} aria-label={t('Next episode')}><IconNext /></button>}
          <button type="button" className={'pbm-btn' + (p.remoteOn ? ' on' : '')} onClick={p.onRemote} title={t('Show or hide WittyRemote (R)')} aria-label={t('Show or hide WittyRemote (R)')} aria-pressed={p.remoteOn}><IconRemote /></button>
          <button type="button" className="pbm-btn pbm-end" onClick={p.onExpand} title={t('Full player')} aria-label={t('Full player')}><IconExpand /></button>
          <button type="button" className="pbm-btn" onClick={p.onClose} title={t('Stop')} aria-label={t('Stop')}><IconClose /></button>
        </div>
      </div>
      {p.duration > 0 && (
        <div className="pbm-line" role="progressbar" aria-label={t('Position')} aria-valuemin={0} aria-valuemax={Math.round(p.duration)} aria-valuenow={Math.round(Math.min(p.now, p.duration))}>
          <i style={{ inlineSize: part + '%' }} />
        </div>
      )}
    </div>
  )
}
