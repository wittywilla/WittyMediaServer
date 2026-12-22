// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { t } from '../../../i18n'
import type { AutoSkip, ContentChoices } from '../../api/client.generated'
import type { SearchEntry } from '../form'

export const SKIPS: { key: keyof AutoSkip; id: string; title: () => string; desc: () => string }[] = [
  { key: 'intros', id: 'playback-skip-intros', title: () => t('Skip intros'), desc: () => t('Jumps to where the intro ends.') },
  { key: 'recaps', id: 'playback-skip-recaps', title: () => t('Skip recaps'), desc: () => t('The “previously on” before an episode.') },
  { key: 'credits', id: 'playback-skip-credits', title: () => t('Skip credits'), desc: () => t('Goes on to the next episode when the credits start, after a short countdown you can stop.') },
  { key: 'adverts', id: 'playback-skip-adverts', title: () => t('Skip adverts'), desc: () => t('Advert breaks left in a recording.') },
  { key: 'previews', id: 'playback-skip-previews', title: () => t('Skip previews'), desc: () => t('A look at the next episode, where someone marked one.') },
  { key: 'others', id: 'playback-skip-others', title: () => t('Skip other marked parts'), desc: () => t('Anything else someone marked to skip.') },
  { key: 'asFileSays', id: 'playback-skip-file', title: () => t('Do as the video’s file says'), desc: () => t('A video can say to skip a part by itself. Off, you are offered a button instead.') },
]

export const CATEGORIES: { key: Exclude<keyof ContentChoices, 'atLeast'>; id: string; title: () => string }[] = [
  { key: 'violence', id: 'playback-content-violence', title: () => t('Violence') },
  { key: 'language', id: 'playback-content-language', title: () => t('Strong language') },
  { key: 'nudity', id: 'playback-content-nudity', title: () => t('Nudity') },
  { key: 'sex', id: 'playback-content-sex', title: () => t('Sex') },
  { key: 'drugs', id: 'playback-content-drugs', title: () => t('Drugs') },
  { key: 'frightening', id: 'playback-content-frightening', title: () => t('Frightening scenes') },
  { key: 'flashing', id: 'playback-content-flashing', title: () => t('Flashing images') },
  { key: 'discrimination', id: 'playback-content-discrimination', title: () => t('Discrimination') },
  { key: 'other', id: 'playback-content-other', title: () => t('Other marked content') },
]

export const skipEntries: SearchEntry[] = [
  ...SKIPS.map((s) => ({ page: 'autoskip', id: s.id, title: s.title, desc: s.desc })),
  ...CATEGORIES.map((c) => ({ page: 'autoskip', id: c.id, title: c.title })),
  { page: 'autoskip', id: 'playback-content-strength', title: () => t('Only when it is at least') },
  { page: 'playback', id: 'playback-whats-new', title: () => t('Show what’s new after updates') },
]
