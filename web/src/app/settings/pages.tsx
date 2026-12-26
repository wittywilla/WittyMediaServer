// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The pages Settings has of its own, by the last part of their address: one line each. Which of them the menu lists, in
// which group, under which words and icon, is the SDK's settings menu (sdui/settingsMenu.ts), the same in every app.
import { lazy, type ComponentType } from 'react'
import LANGS from 'virtual:languages'
import { t } from '../../i18n'
import type { Account } from '../api/client.generated'
import { LegalSettings } from '../Legal'
import { About, General } from './General'
import { Language } from './Language'
import { Quality } from './Quality'
import { TvModePage } from './TvMode'
import { YourAccount } from './YourAccount'
import { filesLevel } from '../files/platform'

export type Page = {
  slug: string
  title: () => string
  shown: (me: Account) => boolean
  page: ComponentType
  /** Has addresses below its own, which it answers itself. */
  below?: true
  /** For a page the menu has no row for: the group of the menu it is listed in, and its icon there. */
  group?: string
  icon?: string
  /** More words a search finds it by. */
  words?: () => string
}

const admin = (me: Account) => me.role === 'admin'
// Adults look after kids' accounts, so they have a page of people too; kids and guests are looked after.
const adult = (me: Account) => me.role === 'admin' || me.role === 'adult'
const all = () => true

// A page comes when it is opened: nobody opens them all, and most people open two or three.
const named = <K extends string>(load: () => Promise<Record<K, ComponentType>>, name: K) => lazy(() => load().then((m) => ({ default: m[name] })))

// A page the server draws, the same in every app.
// A page the server draws stays among the settings, with their side list and the way back.
const ScreenPage = lazy(() => import('../screens/ScreenPage'))
const drawn = (id: string): ComponentType => function Drawn() { return <ScreenPage key={id} page={id} params={{}} /> }

export const PAGES: Page[] = [
  // Yours
  { slug: 'account', title: () => t('Your account'), shown: all, page: YourAccount, words: () => t('password name picture devices two-step sign in change password log in') },
  { slug: 'language', title: () => t('Language'), shown: all, page: Language, group: 'yours', icon: 'Globe', words: () => [...Object.values(LANGS).map((l) => l.word), t('Region'), t('Time zone'), t('Date style'), t('Numbers')].join(' ') },
  { slug: 'tv-mode', title: () => t('TV mode'), shown: all, page: TvModePage, group: 'device', icon: 'Tv', words: () => t('remote control big screen across the room') },
  { slug: 'quality', title: () => t('Video quality'), shown: all, page: Quality, words: () => t('streaming data bitrate resolution') },
  { slug: 'sharing', title: () => t('Share links'), shown: adult, page: named(() => import('./Sharing'), 'Sharing') },
  { slug: 'security', title: () => t('Sign-in and security'), shown: all, page: named(() => import('./network/Security'), 'SecuritySettings'), group: 'account', icon: 'Lock', words: () => t('sign-in screen PIN devices sessions locked out') },
  { slug: 'activity', title: () => t('Activity'), shown: all, page: named(() => import('./network/Activity'), 'ActivitySettings'), words: () => t('history watched statistics') },
  { slug: 'notifications', title: () => t('Notifications'), shown: all, page: named(() => import('./network/Notifications'), 'NotificationSettings'), words: () => t('sound quiet alerts') },
  { slug: 'appearance', title: () => t('Appearance'), shown: all, page: named(() => import('./AppearanceArea'), 'AppearanceArea'), below: true, words: () => t('theme colors dark light layout look motion television player spacing server name logo dark mode night mode') },
  { slug: 'year', title: () => t('Your year'), shown: all, page: named(() => import('./YourYear'), 'YourYear'), words: () => t('watched review statistics') },
  { slug: 'coming', group: 'yours', icon: 'Calendar', title: () => t('Coming up'), shown: all, page: drawn('coming/up'), words: () => t('new episodes dates calendar') },
  { slug: 'wishes', group: 'yours', icon: 'Star', title: () => t('Wishes'), shown: (me) => me.role !== 'guest', page: drawn('wishes/mine'), words: () => t('ask for a title request') },
  // Household
  { slug: 'people', title: () => t('People'), shown: adult, page: named(() => import('./People'), 'People'), words: () => t('profiles accounts kids guests parental limits screen time age ratings children child family') },
  // Server
  { slug: 'general', title: () => t('General'), shown: admin, page: General, group: 'server', icon: 'Tune', words: () => t('server name sign-in screen PIN age rating country') },
  { slug: 'pages', title: () => t('Pages and menu'), shown: admin, page: named(() => import('./PagesAndMenu'), 'PagesAndMenu'), below: true, words: () => t('home sections arrange navigation publish') },
  { slug: 'libraries', title: () => t('Libraries'), shown: admin, page: named(() => import('./Libraries'), 'Libraries'), words: () => t('folders scan') },
  { slug: 'matches', title: () => t('Fix matches'), shown: admin, page: named(() => import('./Matches'), 'Matches'), words: () => t('unmatched wrong title naming rules renumber') },
  { slug: 'tidy-music', title: () => t('Tidy music'), shown: admin, page: named(() => import('./TidyMusic'), 'TidyMusic'), group: 'server', icon: 'Wand', words: () => t('albums split unknown album artists twice duplicates merge clean up') },
  { slug: 'lyrics', title: () => t('Lyrics and karaoke'), shown: admin, page: named(() => import('./Lyrics'), 'LyricsAndKaraoke'), group: 'server', icon: 'Audio' },
  { slug: 'modules', title: () => t('Modules'), shown: admin, page: named(() => import('./modules/Modules'), 'Modules'), below: true, words: () => t('store install update channel nightly testing alpha beta stable') },
  { slug: 'module-protection', group: 'modules', icon: 'Shield', title: () => t('Module protection'), shown: admin, page: named(() => import('./modules/Protection'), 'ModuleProtection'), words: () => t('box sandbox limits safety run without') },
  { slug: 'data-folder', title: () => t('Data folder'), shown: admin, page: named(() => import('./DataFolder'), 'DataFolder') },
  { slug: 'network', title: () => t('Network'), shown: admin, page: named(() => import('./network/Network'), 'NetworkSettings'), words: () => t('port address home network discovery') },
  { slug: 'remote', title: () => t('Remote access'), shown: admin, page: named(() => import('./network/Remote'), 'RemoteSettingsPage'), words: () => t('away from home domain certificate port forwarding VPN') },
  { slug: 'p2p', title: () => t('Away from home'), shown: all, page: named(() => import('./network/P2p'), 'PrivateConnections'), group: 'household', icon: 'Network', words: () => t('away from home private connections peer to peer relay code invite') },
  { slug: 'relay', title: () => t('Relay'), shown: admin, page: named(() => import('./network/Relay'), 'RelayPage'), group: 'household', icon: 'Server', words: () => t('relay code friend server away from home help') },
  { slug: 'remote-control', title: () => t('Remote control and watch parties'), shown: admin, page: named(() => import('./network/RemoteControl'), 'RemoteControlSettings'), group: 'server', icon: 'Devices' },
  { slug: 'metadata', title: () => t('Metadata and artwork'), shown: admin, page: named(() => import('./server/Metadata'), 'Metadata'), words: () => t('posters details sources keys metadata folder anime titles') },
  { slug: 'playback', title: () => t('Playback'), shown: admin, page: named(() => import('./server/Playback'), 'Playback'), words: () => t('resume next episode auto skip intros credits content filters subtitles captions sound language') },
  { slug: 'autoskip', group: 'yours', icon: 'Skip', title: () => t('Auto skip and content filters'), shown: all, page: named(() => import('./server/AutoSkip'), 'AutoSkip'), words: () => t('skip intros credits recaps filters') },
  { slug: 'transcoding', title: () => t('Converting while you watch'), shown: admin, page: named(() => import('./server/Transcoding'), 'Transcoding'), words: () => t('convert while playing graphics chip hardware quality codec') },
  { slug: 'library-transcoding', title: () => t('Converting your library'), shown: admin, page: named(() => import('./server/LibraryTranscoding'), 'LibraryTranscoding'), words: () => t('convert the library ahead of time space saved originals') },
  { slug: 'library-health', group: 'server', icon: 'Activity', title: () => t('Library health'), shown: admin, page: named(() => import('./server/LibraryHealth'), 'LibraryHealth'), words: () => t('missing files broken unmatched duplicates') },
  { slug: 'suggested-collections', group: 'server', icon: 'Movie', title: () => t('Suggested collections'), shown: admin, page: named(() => import('./server/SuggestedCollections'), 'SuggestedCollections'), words: () => t('series director season make collection') },
  { slug: 'versions', group: 'server', icon: 'Movie', title: () => t('Versions'), shown: admin, page: named(() => import('./server/Versions'), 'Versions'), words: () => t('same movie twice quality join part duplicates') },
  { slug: 'missing', group: 'server', icon: 'Calendar', title: () => t('Missing episodes'), shown: admin, page: drawn('coming/missing'), words: () => t('episodes that came out and are not here') },
  { slug: 'room', group: 'server', icon: 'Folder', title: () => t('Make room'), shown: admin, page: drawn('room/make'), words: () => t('free space delete biggest not watched duplicates holding folder') },
  { slug: 'all-wishes', group: 'server', icon: 'Star', title: () => t("Everyone's wishes"), shown: admin, page: drawn('wishes/all'), words: () => t('people asked for titles answer') },
  { slug: 'module-settings', title: () => t('Module settings'), shown: all, page: named(() => import('./modules/ModuleSettings'), 'ModuleSettings'), below: true },
  { slug: 'files', title: () => t('Files'), shown: (me) => admin(me) && filesLevel() !== 'none', page: named(() => import('../files/FileManager'), 'FilesPage'), group: 'maintenance', icon: 'Folder', words: () => t('file manager browse folders drives disk space') },
  { slug: 'diagnoser', title: () => t('Disc check'), shown: admin, page: named(() => import('../modules/Diagnoser'), 'Diagnoser') },
  // Maintenance
  { slug: 'tasks', title: () => t('Tasks'), shown: admin, page: named(() => import('./Tasks'), 'Tasks'), group: 'maintenance', icon: 'Activity', words: () => t('scan running schedule') },
  { slug: 'updates', title: () => t('Updates'), shown: admin, page: named(() => import('./Updates'), 'Updates'), group: 'maintenance', icon: 'Download', words: () => t('version new release') },
  { slug: 'logs', title: () => t('Logs'), shown: admin, page: lazy(() => import('./logs/Logs')), words: () => t('errors crashes report bundle') },
  { slug: 'backup', title: () => t('Backup'), shown: admin, page: named(() => import('./Backup'), 'Backup'), words: () => t('restore copy schedule') },
  { slug: 'bring', title: () => t('Bring your things over'), shown: admin, page: named(() => import('../bring/Bring'), 'BringPage'), group: 'maintenance', icon: 'Download', words: () => t('import move from another server watched history ratings lists people CSV') },
  { slug: 'repair', title: () => t('Repair'), shown: admin, page: named(() => import('./Repair'), 'Repair'), words: () => t('check database fix') },
  { slug: 'reset', title: () => t('Reset'), shown: admin, page: named(() => import('./Reset'), 'Reset'), words: () => t('start over delete everything') },
  // Help
  { slug: 'about', title: () => t('About'), shown: all, page: About, words: () => t('version') },
  { slug: 'legal', title: () => t('Legal'), shown: all, page: LegalSettings },
  { slug: 'formats', title: () => t('Supported formats'), shown: all, page: named(() => import('./Formats'), 'Formats'), group: 'help', icon: 'Movie', words: () => t('subtitles sound video files') },
  { slug: 'open', title: () => t('Settings'), shown: all, page: named(() => import('./Opened'), 'Opened'), below: true },
  // What modules and the server add to the account and admin menus (shared/settings/inside.ts).
  { slug: 'm', title: () => t('Settings'), shown: all, page: named(() => import('./Inside'), 'InsidePage'), below: true },
  { slug: 'v', title: () => t('Settings'), shown: all, page: named(() => import('./Inside'), 'InsideView'), below: true },
  { slug: 'licenses', title: () => t('Open-source licenses'), shown: all, page: named(() => import('./Licenses'), 'Licenses') },
]

/** Rows of the menu whose page here has another address than the menu's. */
export const BY_ROW: Record<string, string> = {
  names: 'account', password: 'account', twoStep: 'account', devices: 'account', profiles: 'people',
  shareLinks: 'sharing', libraries: 'libraries', fixMatches: 'matches', moduleStore: 'modules',
  aboutServer: 'about', legal: 'legal', licences: 'licenses', yourYear: 'year',
}
