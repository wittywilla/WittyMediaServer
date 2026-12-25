// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The details of a conversion recipe: picture, sound and subtitles.
import type { ReactNode } from 'react'
import { t } from '../../../i18n'
import { LANGUAGES, languageName } from '../../../languages'
import { Button } from '../../../ui/Button'
import { Select, Switch } from '../../../ui/Field'
import type { ConversionAudio, ConversionCapabilities, ConversionPolicy, ConversionSubtitles, ConversionVideo } from '../../api/client.generated'
import { Row } from '../../ui/parts'
import './server.css'

type Opt = { value: string; label: string }
function Pick({ label, desc, value, options, onChange, disabled }: { label: string; desc?: string; value: string | number; options: Opt[]; onChange: (v: string) => void; disabled?: boolean }) {
  return <Row label={label} desc={desc}><Select value={String(value)} disabled={disabled} options={options} onChange={(e) => onChange(e.target.value)} /></Row>
}
function Yes({ label, desc, value, onChange, disabled }: { label: string; desc?: string; value: boolean; onChange: (v: boolean) => void; disabled?: boolean }) {
  return <Row label={label} desc={desc}><Switch label={label} checked={value} disabled={disabled} onChange={onChange} /></Row>
}
const Fold = ({ title, children }: { title: string; children: ReactNode }) => <details className="sf-more"><summary>{title}</summary>{children}</details>

export function Recipe({ policy: p, can, onChange }: { policy: ConversionPolicy; can: ConversionCapabilities; onChange: (p: ConversionPolicy) => void }) {
  const v = p.video ?? {}, a = p.audio ?? {}, s = p.subtitles ?? {}
  const change = (next: ConversionPolicy) => onChange({ ...next, preset: 'custom' })
  const video = (patch: Partial<ConversionVideo>) => change({ ...p, video: { ...v, ...patch } })
  const audio = (patch: Partial<ConversionAudio>) => change({ ...p, audio: { ...a, ...patch } })
  const subs = (patch: Partial<ConversionSubtitles>) => change({ ...p, subtitles: { ...s, ...patch } })
  const keep = t('Keep'), remove = t('Remove')
  const yesNo = [{ value: 'keep', label: keep }, { value: 'drop', label: remove }]
  const converting = (v.codec ?? 'keep') !== 'keep'
  const numbers = (list: number[], now: number, label: (n: number) => string) => [...new Set([...list, now])].sort((x, y) => x - y).map((n) => ({ value: String(n), label: label(n) }))
  return (
    <>
      <Fold title={t('Picture details')}>
        <Pick label={t('Picture format')} desc={t('H.264 plays on everything. H.265 and AV1 are much smaller, and older devices may not play them.')} value={v.codec ?? 'keep'} onChange={(x) => video({ codec: x })}
          options={[{ value: 'keep', label: t('Leave as it is') }, { value: 'h264', label: 'H.264' }, { value: 'hevc', label: can.hevc ? 'H.265 (HEVC)' : t('H.265 (HEVC): not in this FFmpeg') }, { value: 'av1', label: can.av1 ? 'AV1' : t('AV1: not in this FFmpeg') }]} />
        <Pick label={t('File type')} desc={t('MP4 plays everywhere and holds fewer kinds of sound and subtitles. MKV holds anything.')} value={p.container ?? 'keep'} onChange={(x) => change({ ...p, container: x })}
          options={[{ value: 'keep', label: t('Keep MP4 and MKV as they are; make others MKV') }, { value: 'mkv', label: 'MKV' }, { value: 'mp4', label: 'MP4' }]} />
        <Pick label={t('Quality')} desc={t('Lower numbers look better and take more room.')} disabled={!converting} value={v.quality ?? 23} onChange={(x) => video({ quality: Number(x) })}
          options={numbers([18, 21, 23, 26, 28], v.quality ?? 23, String)} />
        <Pick label={t('Speed')} desc={t('Slower makes smaller files for the same quality.')} disabled={!converting} value={v.speed ?? 'balanced'} onChange={(x) => video({ speed: x })}
          options={[{ value: 'faster', label: t('Faster') }, { value: 'balanced', label: t('Balanced') }, { value: 'slower', label: t('Slower') }]} />
        <Pick label={t('Largest picture')} desc={t('Anything taller is made this size.')} disabled={!converting} value={v.maxHeight ?? 0} onChange={(x) => video({ maxHeight: Number(x) })}
          options={numbers([0, 480, 720, 1080, 2160], v.maxHeight ?? 0, (n) => (n ? n + 'p' : t('Keep its size')))} />
        <Pick label={t('HDR pictures')} desc={can.toneMap ? t('Ordinary pictures play on every screen, and lose the extra brightness and colour.') : t('This server’s FFmpeg can’t make ordinary pictures, so those files would be left alone.')} value={v.hdr ?? 'keep'} onChange={(x) => video({ hdr: x })}
          options={[{ value: 'keep', label: t('Keep HDR') }, { value: 'tonemap', label: t('Make an ordinary picture') }, { value: 'refuse', label: t('Leave those files alone') }]} />
        <Pick label={t('Dolby Vision')} desc={t('It only survives if the picture isn’t converted.')} value={v.dolbyVision ?? 'keep'} onChange={(x) => video({ dolbyVision: x })}
          options={[{ value: 'keep', label: t('Keep it: leave a file alone rather than lose it') }, { value: 'base', label: t('Convert from the ordinary layer, losing it') }]} />
        <Yes label={t('Make 10-bit pictures 8-bit')} disabled={!converting} value={!!v.eightBit} onChange={(x) => video({ eightBit: x })} />
        <Yes label={t('Deinterlace')} desc={t('Old recordings store two half-pictures per frame. This makes whole ones.')} disabled={!converting} value={!!v.deinterlace} onChange={(x) => video({ deinterlace: x })} />
        <Yes label={t('Make a varying frame rate constant')} disabled={!converting} value={!!v.constantRate} onChange={(x) => video({ constantRate: x })} />
        <Pick label={t('3D movies')} value={v.threeD ?? 'keep'} onChange={(x) => video({ threeD: x })} options={[{ value: 'keep', label: t('Keep both eyes') }, { value: 'flatten', label: t('Keep one eye') }, { value: 'refuse', label: t('Leave those files alone') }]} />
        <Pick label={t('Files with more than one picture')} value={v.extraVideo ?? 'keep'} onChange={(x) => video({ extraVideo: x })} options={[{ value: 'keep', label: t('Keep them all') }, { value: 'drop', label: t('Keep only the main picture') }]} />
        <Pick label={t('Smallest saving worth keeping')} desc={t('A new file that isn’t this much smaller is dropped, and the old one stays.')} disabled={!converting} value={v.minSavingPercent ?? 0} onChange={(x) => video({ minSavingPercent: Number(x) })}
          options={numbers([0, 5, 10, 20, 30], v.minSavingPercent ?? 0, (n) => (n ? t('{n}% smaller', { n }) : t('Any size')))} />
      </Fold>
      <Fold title={t('Sound details')}>
        <Pick label={t('Which sound tracks')} desc={t('At least one track always stays.')} value={a.keep ?? 'all'} onChange={(x) => audio({ keep: x })} options={[{ value: 'all', label: t('Keep them all') }, { value: 'languages', label: t('Only these languages') }]} />
        {a.keep === 'languages' && <Languages label={t('Languages to keep, in this order')} list={a.languages ?? []} onChange={(languages) => audio({ languages })} />}
        {a.keep === 'languages' && <Yes label={t('Also keep the original language')} value={!!a.keepOriginal} onChange={(x) => audio({ keepOriginal: x })} />}
        <Pick label={t('Plays first')} value={a.default ?? ''} onChange={(x) => audio({ default: x })} options={[{ value: '', label: t('What the file says') }, ...LANGUAGES.map(([value, label]) => ({ value, label }))]} />
        <Pick label={t('Tracks that don’t say their language')} value={a.untagged ?? 'keep'} onChange={(x) => audio({ untagged: x })} options={yesNo} />
        <Pick label={t('Label those tracks as')} value={a.untaggedAs ?? ''} onChange={(x) => audio({ untaggedAs: x })} options={[{ value: '', label: t('Leave them unlabelled') }, ...LANGUAGES.map(([value, label]) => ({ value, label }))]} />
        <Pick label={t('Commentary tracks')} value={a.commentary ?? 'keep'} onChange={(x) => audio({ commentary: x })} options={yesNo} />
        <Pick label={t('Audio description')} desc={t('A voice describing what’s on screen.')} value={a.description ?? 'keep'} onChange={(x) => audio({ description: x })} options={yesNo} />
        <Pick label={t('Sound format')} value={a.codec ?? 'keep'} onChange={(x) => audio({ codec: x })} options={[{ value: 'keep', label: t('Leave as it is') }, { value: 'aac', label: 'AAC' }, { value: 'eac3', label: 'Dolby Digital Plus' }, { value: 'ac3', label: 'Dolby Digital' }, ...(can.opus ? [{ value: 'opus', label: 'Opus' }] : [])]} />
        <Pick label={t('Lossless sound')} value={a.lossless ?? 'keep'} onChange={(x) => audio({ lossless: x })} options={[{ value: 'keep', label: keep }, { value: 'convert', label: t('Convert to the format above') }]} />
        <Pick label={t('Object sound (Atmos, DTS:X)')} desc={t('Height and object information doesn’t survive conversion.')} value={a.objects ?? 'keep'} onChange={(x) => audio({ objects: x })} options={[{ value: 'keep', label: keep }, { value: 'convert', label: t('Convert, losing it') }]} />
        <Pick label={t('Most channels')} value={a.maxChannels ?? 0} onChange={(x) => audio({ maxChannels: Number(x) })} options={[{ value: '0', label: t('No limit') }, { value: '8', label: '7.1' }, { value: '6', label: '5.1' }, { value: '2', label: t('Stereo') }]} />
        <Yes label={t('Add a stereo track beside surround')} value={!!a.addStereo} onChange={(x) => audio({ addStereo: x })} />
        <Yes label={t('Put stereo ahead of surround')} disabled={!a.addStereo} value={!!a.stereoFirst} onChange={(x) => audio({ stereoFirst: x })} />
      </Fold>
      <Fold title={t('Subtitle details')}>
        <Pick label={t('Which subtitles')} value={s.keep ?? 'all'} onChange={(x) => subs({ keep: x })} options={[{ value: 'all', label: t('Keep them all') }, { value: 'languages', label: t('Only these languages') }, { value: 'none', label: t('Remove them') }]} />
        {s.keep === 'languages' && <Languages label={t('Subtitle languages to keep, in this order')} list={s.languages ?? []} onChange={(languages) => subs({ languages })} />}
        <Pick label={t('Forced subtitles')} desc={t('Only the lines in another language. Burned-in ones can’t be turned off.')} value={s.forced ?? 'keep'} onChange={(x) => subs({ forced: x })}
          options={[{ value: 'keep', label: t('Keep as tracks') }, { value: 'burn-images', label: t('Burn in if stored as pictures and the file type needs it') }, { value: 'burn', label: t('Always burn into the picture') }, { value: 'drop', label: remove }]} />
        <Pick label={t('SDH subtitles')} desc={t('With sound descriptions.')} value={s.sdh ?? 'keep'} onChange={(x) => subs({ sdh: x })} options={yesNo} />
        <Pick label={t('Subtitles that don’t say their language')} value={s.untagged ?? 'keep'} onChange={(x) => subs({ untagged: x })} options={yesNo} />
        <Pick label={t('Subtitles stored as pictures')} value={s.images ?? 'keep'} onChange={(x) => subs({ images: x })} options={[{ value: 'keep', label: t('Keep them, staying in MKV if need be') }, { value: 'export', label: t('Save them as a file beside the video') }, { value: 'drop', label: remove }]} />
        <Pick label={t('Text subtitles')} value={s.text ?? 'keep'} onChange={(x) => subs({ text: x })} options={[{ value: 'keep', label: t('Keep as they are') }, { value: 'srt', label: t('Make them plain text') }]} />
        <Pick label={t('Subtitle files beside the video')} value={s.sidecars ?? 'leave'} onChange={(x) => subs({ sidecars: x })} options={[{ value: 'leave', label: t('Leave them where they are') }, { value: 'embed', label: t('Move text ones inside the new file') }]} />
      </Fold>
    </>
  )
}

function Languages({ label, list, onChange }: { label: string; list: string[]; onChange: (l: string[]) => void }) {
  const move = (i: number, by: number) => { const n = [...list]; const [x] = n.splice(i, 1); n.splice(i + by, 0, x); onChange(n) }
  return (
    <Row stack label={label}>
      <ol className="srv-list">
        {list.map((c, i) => (
          <li key={c} className="srv-line">
            <span>{languageName(c)}</span>
            <span className="srv-row-actions">
              <Button size="sm" variant="ghost" disabled={i === 0} aria-label={t('Move {name} up', { name: languageName(c) })} onClick={() => move(i, -1)}>{t('Up')}</Button>
              <Button size="sm" variant="ghost" disabled={i === list.length - 1} aria-label={t('Move {name} down', { name: languageName(c) })} onClick={() => move(i, 1)}>{t('Down')}</Button>
              <Button size="sm" variant="ghost" aria-label={t('Remove {name}', { name: languageName(c) })} onClick={() => onChange(list.filter((x) => x !== c))}>{t('Remove')}</Button>
            </span>
          </li>
        ))}
      </ol>
      <Select aria-label={t('Add a language')} value="" onChange={(e) => { if (e.target.value) onChange([...list, e.target.value]) }}
        options={[{ value: '', label: t('Add a language…') }, ...LANGUAGES.filter(([c]) => !list.includes(c)).map(([value, label]) => ({ value, label }))]} />
    </Row>
  )
}
