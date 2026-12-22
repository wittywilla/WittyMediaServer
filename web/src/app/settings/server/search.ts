// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Everything on these pages a settings search can find. Words only: nothing of the pages is loaded with it.
import { entries, type SearchEntry } from '../form/search'
import { healthEntries } from './health.fields'
import { metadataSections } from './metadata.fields'
import { playbackSections } from './playback.fields'
import { skipEntries } from './skip.fields'
import { conversionEntries, metadataExtraEntries } from './transcoding.entries'
import { transcodingSections } from './transcoding.fields'

export const metadataSearch: SearchEntry[] = [...entries('metadata', metadataSections), ...metadataExtraEntries]
export const playbackSearch: SearchEntry[] = [...entries('playback', playbackSections), ...skipEntries]
export const transcodingSearch: SearchEntry[] = entries('transcoding', transcodingSections)
export const libraryTranscodingSearch: SearchEntry[] = conversionEntries
export const libraryHealthSearch: SearchEntry[] = healthEntries
