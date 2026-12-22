// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { t } from '../../i18n'
import { IconClose, IconExpand, IconNext, IconPause, IconPlay, IconPrev, IconRemote } from '../../icons'

type Props = {
  title: string; subtitle: string; playing: boolean; isTitle: boolean
  onPlay: () => void; onPrev: () => void; onNext: () => void; onMenu: () => void; onTitleMenu: () => void
  remoteOn: boolean; onRemote: () => void; onExpand: () => void; onClose: () => void
}

/** The control strip of the minimized player: the essentials of a disc remote plus restore and stop. */
export function MiniBar({ title, subtitle, playing, isTitle, onPlay, onPrev, onNext, onMenu, onTitleMenu, remoteOn, onRemote, onExpand, onClose }: Props) {
  const stop = (f: () => void) => (e: React.MouseEvent) => { e.stopPropagation(); f() }
  return (
    <div className="dp-mini-bar" onClick={(e) => e.stopPropagation()} onDoubleClick={(e) => e.stopPropagation()}>
      <button type="button" className="dp-mini-info" onClick={onExpand} title={t('Full player')}>
        <span className="dp-mini-title">{title}</span>
        <span className="dp-mini-sub">{subtitle}</span>
      </button>
      <div className="dp-mini-btns">
        <button type="button" className="dp-ibtn" onClick={stop(onPrev)} title={t('Previous chapter')} aria-label={t('Previous chapter')}><IconPrev /></button>
        <button type="button" className="dp-ibtn big" onClick={stop(onPlay)} title={isTitle ? t('Play/Pause') : t('Play/Pause menu video')} aria-label={playing ? t('Pause') : t('Play')}>{playing ? <IconPause /> : <IconPlay />}</button>
        <button type="button" className="dp-ibtn" onClick={stop(onNext)} title={t('Next chapter')} aria-label={t('Next chapter')}><IconNext /></button>
        <button type="button" className="dp-btn sm mini-disc" onClick={stop(onMenu)} title={t('Disc menu')}>{t('Menu')}</button>
        <button type="button" className="dp-btn sm mini-disc" onClick={stop(onTitleMenu)} title={t('Title menu')}>{t('Title')}</button>
        <button type="button" className={'dp-ibtn keep' + (remoteOn ? ' on' : '')} onClick={stop(onRemote)} title={t('Remote')} aria-label={t('Remote')} aria-pressed={remoteOn}><IconRemote /></button>
        <button type="button" className="dp-ibtn" onClick={stop(onExpand)} title={t('Full player')} aria-label={t('Full player')}><IconExpand /></button>
        <button type="button" className="dp-ibtn" onClick={stop(onClose)} title={t('Stop')} aria-label={t('Stop')}><IconClose /></button>
      </div>
    </div>
  )
}
