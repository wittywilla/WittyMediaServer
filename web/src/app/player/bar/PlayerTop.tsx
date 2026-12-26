// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The top of the player: the back arrow, the title with the year and how it plays under it, and at the far side the
// party, Play on…, the next episode where there is one, and Mini.
import type { ReactNode } from 'react'
import { t } from '../../../i18n'
import { IconBack, IconDevices, IconMini, IconNext } from '../../../icons'

export function PlayerTop({ title, sub, onBack, party, onPlayOn, onNextEpisode, onMini, extra, onHow, howOpen }: {
  title: string
  /** The year, how it plays: the parts that are known, in order. */
  sub: string[]
  onBack: () => void
  /** The party's own buttons (PartyLink.buttons), drawn as they come. */
  party?: ReactNode
  onPlayOn?: () => void
  onNextEpisode?: () => void
  onMini?: () => void
  extra?: ReactNode
  /** Given, the last part of `sub` is how it plays, and a button that opens How this is playing. */
  onHow?: () => void
  howOpen?: boolean
}) {
  return (
    <div className="pb-top">
      <button type="button" className="pb-ibtn" onClick={onBack} aria-label={t('Back')} title={onMini ? t('Back (keeps playing in the mini player)') : t('Back')}><IconBack /></button>
      <div className="pb-head">
        <h1 className="pb-title"><bdi>{title}</bdi></h1>
        {sub.length > 0 && (onHow
          ? <p className="pb-sub"><span className="pb-sub-rest">{sub.slice(0, -1).map((s) => s + ' · ').join('')}</span><button type="button" className="pb-sub-how" data-menu="info" aria-haspopup="dialog" aria-expanded={!!howOpen} title={t('How this is playing')} onClick={onHow}>{sub[sub.length - 1]}</button></p>
          : <p className="pb-sub">{sub.join(' · ')}</p>)}
      </div>
      {/* The buttons move as one: on a narrow screen to a line of their own, so the title keeps its room. */}
      <div className="pb-acts">
        {extra}
        {party}
        {onPlayOn && <button type="button" className="pb-chip" onClick={onPlayOn} aria-label={t('Play on another device')}><IconDevices /><span className="pb-lbl">{t('Play on…')}</span></button>}
        {onNextEpisode && <button type="button" className="pb-chip" onClick={onNextEpisode}><span className="pb-lbl pb-always">{t('Next episode')}</span><IconNext /></button>}
        {onMini && <button type="button" className="pb-chip" onClick={onMini} aria-label={t('Mini player')}><IconMini /><span className="pb-lbl">{t('Mini')}</span></button>}
      </div>
    </div>
  )
}
