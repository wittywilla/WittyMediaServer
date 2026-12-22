// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { t } from '../../../i18n'
import type { SectionSpec } from '../form'
import { GraphicsPaths, HardwareEncoders } from './Hardware'
import { heightOptions } from './playback.fields'
import { QualityProfiles } from './QualityProfiles'

export const PRESETS = ['ultrafast', 'superfast', 'veryfast', 'faster', 'fast', 'medium', 'slow', 'slower', 'veryslow']
const crfWords = (c: number) => (c <= 18 ? t('looks the same as the source') : c <= 21 ? t('high') : c <= 24 ? t('good') : t('small files'))
// The slider's ends are the sensible ones; a level another app set beyond them widens it, so it isn't changed by looking.
function QualityLevel({ value, set, disabled }: { value: number; set: (v: number) => void; disabled: boolean }) {
  return (
    <span className="sf-number">
      <input type="range" min={Math.min(16, value)} max={Math.max(30, value)} step={1} value={value} disabled={disabled} aria-label={t('Quality level')}
        aria-valuetext={t('{level}: {words}', { level: value, words: crfWords(value) })} onChange={(e) => set(Number(e.target.value))} />
      <span className="set-row-desc" role="status">{t('{level}: {words}', { level: value, words: crfWords(value) })}</span>
    </span>
  )
}
const rates = (list: number[], none: string) => [{ value: '0', label: none }, ...list.map((v) => ({ value: String(v), label: v >= 1000 ? t('{rate} Mb/s', { rate: v / 1000 }) : t('{rate} kb/s', { rate: v }) }))]

export const transcodingSections: SectionSpec[] = [
  {
    id: 'transcoding-playback',
    title: () => t('Playback'),
    fields: [
      { id: 'transcoding-direct-play', name: 'directPlay', in: 'playback', kind: 'switch', title: () => t('Allow direct play'), desc: () => t('Files a device can play as they are get sent untouched: full quality, no processor work, instant seeking. Off sends every file through conversion, which is mainly useful for testing.') },
      { id: 'transcoding-max-height', name: 'maxHeight', in: 'playback', kind: 'choice', numeric: true, title: () => t('Maximum resolution'), desc: () => t('Taller videos are converted down to this while playing. 720p is about half the work of 1080p.'), options: () => heightOptions(t('Source')) },
      { id: 'transcoding-max-rate', name: 'maxKbps', in: 'playback', kind: 'number', zeroOr: 250, zeroMeans: () => t('No limit'), unit: () => t('kb/s'), title: () => t('Most data anyone is sent'), desc: () => t('Picture and sound together. 0 is no limit.') },
      { id: 'transcoding-sound-codec', name: 'soundCodec', in: 'playback', kind: 'choice', title: () => t('Sound format while converting'), desc: () => t('AAC works nearly everywhere. Choose MP3 only for a browser that can’t play AAC.'), options: () => [{ value: 'aac', label: 'AAC' }, { value: 'mp3', label: 'MP3' }] },
      { id: 'transcoding-low-power', name: 'lowPower', in: 'playback', kind: 'switch', title: () => t('Weak computer'), desc: () => t('Conversions take the least work and scans read one file at a time.') },
    ],
  },
  {
    id: 'transcoding-hardware',
    title: () => t('Hardware encoders'),
    desc: () => t('A graphics chip can convert video for a fraction of the processor work. Each encoder is tested on this machine, and the first ticked one that works is used.'),
    fields: [
      { id: 'transcoding-encoders', name: 'hwEncoders', kind: 'custom', title: () => t('Encoders'), render: ({ value, set }) => <HardwareEncoders value={String(value ?? 'auto')} onChange={set} /> },
      { id: 'transcoding-gpu-paths', name: 'gpuPathsOff', in: 'playback', kind: 'custom', title: () => t('More work on the graphics chip'), desc: () => t('A file the chip can’t decode, or a job that fails on it, goes on with the processor instead.'), render: ({ value, set }) => <GraphicsPaths off={(value as string[] | undefined) ?? []} onChange={set} /> },
    ],
  },
  {
    id: 'transcoding-quality',
    title: () => t('Picture quality'),
    desc: () => t('These apply to streams started after saving.'),
    moreTitle: () => t('Expert: FFmpeg options'),
    fields: [
      { id: 'transcoding-mode', name: 'qualityMode', in: 'playback', kind: 'choice', segmented: true, title: () => t('Settings shown'), options: () => [{ value: 'easy', label: t('Easy') }, { value: 'advanced', label: t('Advanced') }, { value: 'expert', label: t('Expert') }] },
      { id: 'transcoding-profile', name: 'qualityProfile', in: 'playback', kind: 'custom', title: () => t('Quality profile'), showIf: (get) => get('transcoding-mode') === 'easy', render: ({ value, set }) => <QualityProfiles value={String(value ?? '')} onChange={set} /> },
      { id: 'transcoding-preset', name: 'preset', in: 'playback', kind: 'choice', title: () => t('Encoder speed'), showIf: (get) => get('transcoding-mode') !== 'easy', desc: () => t('Faster settings use less processor and need more data for the same picture. Hardware encoders use their own nearest setting.'), options: () => PRESETS.map((p) => ({ value: p, label: p === 'veryfast' ? t('{preset} (default)', { preset: p }) : p })) },
      { id: 'transcoding-crf', name: 'crf', in: 'playback', kind: 'custom', title: () => t('Quality level'), showIf: (get) => get('transcoding-mode') !== 'easy', desc: () => t('Lower looks better and sends more data. 21 is the default, and 23 to 26 suit phones and slow connections.'), render: ({ value, set, disabled }) => <QualityLevel value={Number(value ?? 21)} set={set} disabled={disabled} /> },
      { id: 'transcoding-video-rate', name: 'videoMaxKbps', in: 'playback', kind: 'choice', numeric: true, title: () => t('Bitrate limit'), showIf: (get) => get('transcoding-mode') !== 'easy', desc: () => t('The most data a converted picture may use. 4 Mb/s suits 720p and 8 Mb/s suits 1080p. With no limit, quality decides.'), options: () => rates([2000, 4000, 8000, 12000, 20000], t('No limit')) },
      { id: 'transcoding-audio-rate', name: 'audioKbps', in: 'playback', kind: 'choice', numeric: true, title: () => t('Stereo sound bitrate'), showIf: (get) => get('transcoding-mode') !== 'easy', desc: () => t('160 kb/s sounds the same as the source to most people, and 256 kb/s suits music.'), options: () => rates([128, 160, 192, 256, 320], t('192 kb/s (default)')) },
    ],
    more: [
      { id: 'transcoding-video-args', name: 'videoArgs', in: 'playback', kind: 'text', mono: true, placeholder: '-preset slow -crf 20 -tune film', title: () => t('Encoder options'), showIf: (get) => get('transcoding-mode') === 'expert', desc: () => t('These replace the encoder’s options. Empty keeps the ones from the settings above. Only options that tune the encoder are accepted.') },
      { id: 'transcoding-output-args', name: 'outputArgs', in: 'playback', kind: 'text', mono: true, placeholder: '-threads 4', title: () => t('Extra options'), showIf: (get) => get('transcoding-mode') === 'expert', desc: () => t('These are added to the output, such as -threads 4 to leave cores free. Wrong options make conversions fail, which the log explains.') },
    ],
  },
]
