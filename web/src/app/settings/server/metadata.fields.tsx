// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { languageNameHere, t } from '../../../i18n'
import { UI_LANGUAGES } from '../../../languages'
import type { SectionSpec } from '../form'
import { KeyTest } from './KeyTest'

export const metadataSections: SectionSpec[] = [
  {
    id: 'metadata-sources',
    title: () => t('Built-in sources'),
    desc: () => t('Where titles, posters, plots and ratings come from. What is inside your files and NFO files comes first, then your own agents, in order, then these.'),
    fields: [
      { id: 'metadata-tvmaze', name: 'tvmaze', in: 'values', kind: 'switch', title: () => 'TVmaze', desc: () => t('TV shows: episode titles, plots and pictures. No key needed. Used until there is a TheTVDB key.') },
      { id: 'metadata-wikidata', name: 'wikidata', in: 'values', kind: 'switch', title: () => t('Wikidata and Wikipedia'), desc: () => t('Movies: facts, ratings and plot summaries, without posters. No key needed. Used until there is a TMDB key.') },
      { id: 'metadata-musicbrainz', name: 'musicbrainz', in: 'values', kind: 'switch', title: () => t('MusicBrainz and the Cover Art Archive'), desc: () => t('Audio CD images: album and track names and covers. A disc is looked up by its track lengths and nothing else. No key needed.') },
      { id: 'metadata-anilist', name: 'anilist', kind: 'info', title: () => 'AniList', desc: () => t('Anime libraries: titles in your chosen language, plots, posters and episode numbering. Anime titles are sent to AniList.'), show: () => <span className="set-pill">{t('Always on')}</span> },
      { id: 'metadata-radio-directory', name: 'radioDirectory', in: 'values', kind: 'switch', title: () => t('Radio station directory'), desc: () => t('A free directory of internet radio stations to search. It is told what you search for, never what anyone listens to.') },
      { id: 'metadata-radio-checks', name: 'radioChecks', in: 'values', kind: 'switch', title: () => t('Check radio stations in the background'), desc: () => t('Tries each station about once a week, which contacts stations while nobody is listening.') },
    ],
  },
  {
    id: 'metadata-keys',
    title: () => t('Keys'),
    desc: () => t('Some sources need a free key from their website. A saved key is never shown again.'),
    fields: [
      { id: 'metadata-tmdb-key', name: 'tmdbKey', kind: 'secret', title: () => t('TMDB key'), note: (s) => s.filmPosterNote, desc: () => t('Posters, plots and ratings for movies and TV. This product uses the TMDB API but is not endorsed or certified by TMDB.'), extra: (get) => <KeyTest provider="tmdb" apiKey={get('metadata-tmdb-key')} /> },
      { id: 'metadata-tvdb-key', name: 'tvdbKey', kind: 'secret', title: () => t('TheTVDB key'), desc: () => t('Detailed TV episode information. Metadata provided by TheTVDB.'), extra: (get) => <KeyTest provider="tvdb" apiKey={get('metadata-tvdb-key')} pin={get('metadata-tvdb-pin')} /> },
      { id: 'metadata-tvdb-pin', name: 'tvdbPin', kind: 'secret', maxLength: 128, title: () => t('TheTVDB PIN'), desc: () => t('Only if your key came with one.') },
      { id: 'metadata-guide-key', name: 'guideKey', kind: 'secret', title: () => t('TV guide key'), desc: () => t('For TV listings from a guide service that needs one.') },
    ],
  },
  {
    id: 'metadata-anime',
    title: () => t('Anime'),
    fields: [
      {
        id: 'metadata-anime-in', name: 'animeIn', in: 'values', kind: 'choice', title: () => t('Where anime from TV libraries appears'), desc: () => t('Shows with the genre “Anime”. Needs an Anime library.'),
        options: () => [{ value: 'both', label: t('Anime and TV libraries') }, { value: 'anime', label: t('Only the Anime library') }],
      },
      {
        id: 'metadata-anime-titles', name: 'animeTitles', in: 'values', kind: 'choice', title: () => t('Title language'), desc: () => t('How anime titles are written.'),
        options: () => [{ value: 'english', label: t('English') }, { value: 'romaji', label: t('Rōmaji') }, { value: 'native', label: t('Japanese') }],
      },
    ],
  },
  {
    id: 'metadata-languages',
    title: () => t('Language'),
    fields: [
      {
        id: 'metadata-language', name: 'metadataLanguage', in: 'values', kind: 'choice', title: () => t('Posters and descriptions'), desc: () => t('Where a text is missing in this language, the English one is shown. Titles already in your libraries keep what they have until they are fetched again.'),
        options: () => [{ value: '', label: t('The server’s language') }, ...UI_LANGUAGES.map((code) => ({ value: code, label: languageNameHere(code) }))],
      },
    ],
  },
  {
    id: 'metadata-artwork',
    title: () => t('Artwork'),
    fields: [
      {
        id: 'metadata-no-poster', name: 'noPoster', kind: 'choice', title: () => t('When a movie or video has no poster'), desc: () => t('Titles already in your libraries keep what they have until they are scanned again or you choose another.'),
        options: () => [{ value: 'frame', label: t('A frame from the video') }, { value: 'title', label: t('A poster made from its title') }, { value: 'none', label: t('Nothing: a plain card') }],
      },
    ],
  },
  {
    id: 'metadata-saving',
    title: () => t('Saving information'),
    fields: [
      { id: 'metadata-save', name: 'saveMetadata', kind: 'switch', title: () => t('Save information and artwork next to your media'), desc: () => t('Writes pictures and .nfo files into your media folders. Files already there are kept. Turn this off if another server still uses these folders.') },
      { id: 'metadata-save-witty', name: 'saveWittyinfo', kind: 'switch', title: () => t('Write .wittyinfo and .wittyaudio files next to your media'), desc: () => t('Keeps edits to scenes, skips, songs and albums in a file beside each one, so they go wherever it goes. Needs the setting above.'), disabledIf: (get) => get('metadata-save') !== true },
    ],
  },
]
