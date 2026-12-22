// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { num, t } from '../../../i18n'
import { LANGUAGES } from '../../../languages'
import type { Choice, SectionSpec } from '../form'

// Each language as its own speakers write it.
const ownName = (code: string) => { try { return new Intl.DisplayNames([code], { type: 'language' }).of(code) ?? code } catch { return code } }
const languages = (none: string): Choice[] => [{ value: '', label: none }, ...LANGUAGES.map(([code]) => ({ value: code, label: ownName(code) }))]

export const heightOptions = (none: string): Choice[] => [
  { value: '0', label: none }, { value: '480', label: '480p' }, { value: '720', label: '720p' }, { value: '1080', label: '1080p' }, { value: '1440', label: '1440p' }, { value: '2160', label: t('2160p (4K)') },
]

export const playbackSections: SectionSpec[] = [
  {
    id: 'playback-player',
    title: () => t('Player'),
    fields: [
      {
        id: 'playback-max-speed', name: 'maxSpeedPercent', in: 'playback', kind: 'choice', numeric: true, title: () => t('Fastest playback speed'),
        desc: () => t('Viewers pick a speed in every player, and voices keep their pitch. Above 4×, most browsers mute the sound, and a video being converted must convert faster than it plays.'),
        options: () => [200, 400, 600, 800, 1600].map((v) => ({ value: String(v), label: v === 400 ? t('4× (recommended)') : num(v / 100) + '×' })),
      },
      {
        id: 'playback-episode-view', name: 'episodeLayout', kind: 'choice', segmented: true, title: () => t('Episode lists'),
        desc: () => t('How a show’s episodes are listed. You can choose otherwise for one show on its page, and each profile’s own choice comes first.'),
        options: () => [{ value: 'cards', label: t('Cards') }, { value: 'list', label: t('List') }],
      },
      { id: 'playback-audio-language', name: 'audioLanguage', in: 'playback', kind: 'choice', title: () => t('Sound language'), desc: () => t('For anyone who hasn’t chosen one.'), options: () => languages(t('What the file says')) },
      { id: 'playback-subtitle-language', name: 'subtitleLanguage', in: 'playback', kind: 'choice', title: () => t('Subtitle language'), desc: () => t('For anyone who hasn’t chosen one, shown when the sound is in another language.'), options: () => languages(t('Show none')) },
    ],
  },
  {
    id: 'playback-away',
    title: () => t('Away from home'),
    desc: () => t('How videos travel to viewers who aren’t on your network.'),
    fields: [
      {
        id: 'playback-remote-streaming', name: 'remoteStreaming', kind: 'choice', segmented: true, title: () => t('Streaming'),
        desc: () => t('Standard sends the best picture the settings allow. Robust stays smooth on a poor connection: it measures it, steps down in quality rather than stall, and picks up after a drop. It costs the server a little more.'),
        options: () => [{ value: 'standard', label: t('Standard') }, { value: 'robust', label: t('Robust') }],
      },
      { id: 'playback-remote-height', name: 'remoteMaxHeight', in: 'playback', kind: 'choice', numeric: true, title: () => t('Largest picture away from home'), desc: () => t('A viewer can ask for less, not for more.'), options: () => heightOptions(t('No limit')) },
      { id: 'playback-remote-rate', name: 'remoteMaxKbps', in: 'playback', kind: 'number', zeroOr: 250, zeroMeans: () => t('No limit'), unit: () => t('kb/s'), title: () => t('Most data away from home'), desc: () => t('Picture and sound together. 0 is no limit.') },
    ],
  },
]
