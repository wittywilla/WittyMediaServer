// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// "How this is playing" (the chip under the title, key I, More): a small panel over the bar that dims nothing and lists
// what the playback answer says: the way it plays, the file, its picture and sound, and why it isn't played directly.
import { useEffect, useRef, type ReactNode } from 'react'
import { num, t } from '../../../i18n'
import type { Playback } from '../../api/client.generated'
import { plainAudio } from '../media'
import { rate } from '../quality'
import { Menu } from './MoreMenu'
import { methodWords } from './words'

export type PlayInfoData = Pick<Playback, 'method' | 'reasons' | 'source' | 'audioTracks' | 'subtitleTracks' | 'audioTrack' | 'subtitleTrack'>

/** The bar's box as a panel of words: no choices in it, so the focus goes to its Close button. */
export function InfoPanel({ label, className = '', onClose, children }: { label: string; className?: string; onClose: (refocus: boolean) => void; children: ReactNode }) {
  const shut = useRef<HTMLButtonElement | null>(null)
  useEffect(() => { shut.current?.focus({ preventScroll: true }) }, [])
  return (
    <Menu label={label} role="dialog" className={'pbi ' + className} onClose={onClose}>
      {children}
      <button ref={shut} type="button" className="pb-item pbi-close" onClick={() => onClose(true)}>{t('Close')}</button>
    </Menu>
  )
}

const Tech = ({ children }: { children: string }) => <bdi dir="ltr">{children}</bdi>

export function PlayInfo({ info, onClose }: { info: PlayInfoData; onClose: (refocus: boolean) => void }) {
  const src = info.source
  const how = methodWords(info.method)
  const file = [src?.container, src?.bitrateKbps ? rate(src.bitrateKbps, num) : ''].filter(Boolean).join(' · ')
  const size = src?.width && src?.height ? `${src.width}×${src.height}` : ''
  const sound = info.audioTracks.find((a) => a.index === (info.audioTrack ?? plainAudio(info.audioTracks)))?.codec ?? src?.audioCodecs.join(', ') ?? ''
  const subs = info.subtitleTrack === undefined ? '' : info.subtitleTracks.find((s) => s.index === info.subtitleTrack)?.codec ?? ''
  const facts: [string, string][] = [
    [t('The file'), file], [t('Picture'), src?.videoCodec ?? ''], [t('Resolution'), size], [t('Sound'), sound], [t('Subtitles'), subs],
  ]
  return (
    <InfoPanel label={t('How this is playing')} onClose={onClose}>
      {how && <p className="pbi-how">{how}</p>}
      <dl className="pbi-facts">
        {facts.filter(([, v]) => v).map(([k, v]) => <div key={k}><dt>{k}</dt><dd><Tech>{v}</Tech></dd></div>)}
      </dl>
      {info.reasons.length > 0 && (
        <>
          <h3 className="pbi-head">{t('Why it isn’t simpler')}</h3>
          <ul className="pbi-reasons">{info.reasons.map((r) => <li key={r.code}>{r.detail}</li>)}</ul>
        </>
      )}
    </InfoPanel>
  )
}
