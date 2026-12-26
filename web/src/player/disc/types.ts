// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the disc module's routes say (contract/disc-playback.openapi.json): the shapes the player reads and sends.

/** Where a disc starts. */
export type Start =
  | { mode: 'disc' }
  | { mode: 'menu'; menu: 'root' | 'title' | 'audio' | 'subpicture' | 'angle' | 'chapter'; vts?: number }
  | { mode: 'title'; ttn: number; chapter?: number }
  | { mode: 'from'; ttn: number; chapter: number; sec: number }
  | { mode: 'item'; ttn: number; item: number }

export type OpenRequest = {
  start?: Start
  menuLanguage?: string
  audioLanguage?: string
  subtitleLanguage?: string
  wide?: boolean
  angle?: number
  parental?: number
  /** The viewer turned the disc's restrictions off. */
  ignoreLocks?: boolean
}

export type Stream = { url: string; token: string }

export type Track = { n: number; language?: string; codec?: string; channels?: number; purpose?: string; id?: number; external?: boolean }

export type Lock = 'seek' | 'chapter' | 'skip' | 'pause' | 'audio' | 'subtitle' | 'angle'
  | 'secondaryAudio' | 'secondaryVideo' | 'secondaryAudioChange' | 'secondaryVideoChange'

export type TitleView = {
  ttn: number
  chapter?: number
  durationSec: number
  startSec: number
  chapters: number[]
  audio: Track[]
  subtitles: Track[]
  audioStream: number
  subtitleStream: number
  frameW: number
  frameH: number
  aspect?: string
  forcedStream: number
  angle?: number
  angles?: number
  locks?: Lock[]
  palette?: string[]
  /** A Blu-ray's second sounds (a commentary to mix in) and second pictures, and which is on; none for off. */
  secondaryAudio?: Track[]
  secondaryAudioStream?: number
  secondaryVideo?: Track[]
  secondaryVideoStream?: number
}

export type MenuButton = {
  n: number
  x1: number; y1: number; x2: number; y2: number
  up: number; down: number; left: number; right: number
  frames?: number
  num?: number
  soundSelect?: number
  soundPress?: number
  auto?: boolean
  lit?: boolean
  fps?: number
}

export type Menu = {
  width: number
  height: number
  aspect?: string
  buttons: MenuButton[]
  selected?: number
  art: number
  hasOverlay?: boolean
  hasHighlights?: boolean
  buttonsFromSec?: number
  buttonsUntilSec?: number
  forcedAction?: number
  actionAtSec?: number
  inTitle?: boolean
  popup?: boolean
  closed?: boolean
  userTimeoutSec?: number
  hasSounds?: boolean
  /** How long each picture of the page's opening transition stays, in seconds. */
  inEffect?: number[]
}

export type Media = {
  type: 'clip' | 'none'
  token?: string
  loop?: boolean
  durationSec?: number
  /** Seconds the last picture is held once the clip ends; below 0, until the viewer acts. */
  stillSec?: number
  aspect?: string
  startAt?: number
  startSec?: number
}

export type Presentation = {
  kind: 'menu' | 'title' | 'stop'
  serial: number
  reason?: string
  media?: Media
  menu?: Menu
  title?: TitleView
  protected?: boolean
  timerSec?: number
  pause?: boolean
  /** `skip`: the disc's own key that may pass the short clip playing, where its rules allow one. */
  bdj?: { video?: number[]; pointer?: boolean; skip?: 'next' | 'menu' }
}

export type Info = {
  kind?: string
  label?: string
  mainTitle?: number
  titles?: { n: number; durationSec: number; chapters: number; main?: boolean }[]
  notes?: string[]
  hasMenus?: boolean
  stereo3d?: boolean
}

export type Answer = { sessionId: string; presentation: Presentation; stream?: Stream; info?: Info; chapterNames?: string[]
  /** The presentation's music, played beside `stream` (which stays silent of it). */
  music?: Stream
  /** The module keeps this person's sound, subtitles and angle for the disc and has put them back itself. */
  remembers?: boolean }

export type ActionKey = '' | 'up' | 'down' | 'left' | 'right' | 'enter' | 'menu' | 'title' | 'resume' | 'return' | 'next' | 'prev'

export type Action = {
  type: 'press' | 'select' | 'key' | 'ended' | 'title' | 'menu' | 'resume' | 'chapter' | 'audio' | 'subtitle' | 'angle' | 'secondaryAudio' | 'secondaryVideo' | 'tick' | 'pointer'
  button?: number
  key?: ActionKey | string
  ttn?: number
  chapter?: number
  stream?: number
  on?: boolean
  menu?: string
  positionSec?: number
  x?: number
  y?: number
}

export type SubEvent = {
  start: number; end: number
  x: number; y: number; w: number; h: number
  forced?: boolean
  pic?: string
  text?: string
  color?: string
  /** The text's outline colour, #rrggbb. */
  outline?: string
  size?: number
  halign?: number
  valign?: number
  bold?: boolean
  italic?: boolean
}

export type BdjPoll = {
  change: number
  frame?: boolean
  presentation?: Presentation
  sounds?: number[]
  pause?: boolean
  seek?: number
  gone?: boolean
}
