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

// The usual written names of what the server calls a wrapper or a codec: proper names, so not translated. Anything not
// here is shown as it came.
const NAMES: Record<string, string> = {
  matroska: 'Matroska', webm: 'WebM', mp4: 'MP4', mov: 'MOV', m4a: 'M4A', m4v: 'M4V', mpegts: 'MPEG-TS', avi: 'AVI', ogg: 'Ogg', wav: 'WAV',
  h264: 'H.264', avc: 'H.264', avc1: 'H.264', hevc: 'HEVC (H.265)', h265: 'HEVC (H.265)', hvc1: 'HEVC (H.265)', hev1: 'HEVC (H.265)', av1: 'AV1', av01: 'AV1', vp9: 'VP9', vp09: 'VP9', vp8: 'VP8',
  mpeg2video: 'MPEG-2', mpeg4: 'MPEG-4', vc1: 'VC-1',
  aac: 'AAC', ac3: 'AC-3', eac3: 'E-AC-3', dts: 'DTS', truehd: 'TrueHD', flac: 'FLAC', opus: 'Opus', mp3: 'MP3', vorbis: 'Vorbis', alac: 'ALAC',
}
/** A name, or a comma list of them ("matroska,webm"), as people write it. */
const named = (raw: string) => raw.split(',').map((one) => { const w = one.trim(); return NAMES[w.toLowerCase()] ?? w }).filter(Boolean).join(', ')

const Tech = ({ children }: { children: string }) => <bdi dir="ltr">{children}</bdi>

export function PlayInfo({ info, onClose }: { info: PlayInfoData; onClose: (refocus: boolean) => void }) {
  const src = info.source
  const how = methodWords(info.method)
  const file = [src?.container ? named(src.container) : '', src?.bitrateKbps ? rate(src.bitrateKbps, num) : ''].filter(Boolean).join(' · ')
  const size = src?.width && src?.height ? `${src.width}×${src.height}` : ''
  const sound = info.audioTracks.find((a) => a.index === (info.audioTrack ?? plainAudio(info.audioTracks)))?.codec ?? src?.audioCodecs.join(', ') ?? ''
  const subs = info.subtitleTrack === undefined ? '' : info.subtitleTracks.find((s) => s.index === info.subtitleTrack)?.codec ?? ''
  const facts: [string, string][] = [
    [t('The file'), file], [t('Picture'), named(src?.videoCodec ?? '')], [t('Resolution'), size], [t('Sound'), named(sound)], [t('Subtitles'), subs],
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
