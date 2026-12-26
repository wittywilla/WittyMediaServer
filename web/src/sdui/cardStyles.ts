// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Copied from wittywilla/WittyMediaSDK: schemas/sdui/9/catalogue/cardStyles.json
// by web/scripts/sdui-sdk.mjs. Don't edit it: change the SDK, then run `node scripts/sdui-sdk.mjs --update` in web/.
// web/sdui-sdk.json says which commit it is from, and CI checks that it is the same.

/** What a card of one style shows, in reading order, and how many lines its title and subtitle may take. */
export type CardStyle = { shape: string; shows: string[]; titleLines: number; subtitleLines: number; badgeTones?: Record<string, string> }

export const CARD_STYLES: Record<string, CardStyle> = {
  poster: {"shape":"poster","shows":["title","subtitle","progress","watched","unwatched","badges"],"titleLines":2,"subtitleLines":1},
  landscape: {"shape":"landscape","shows":["title","subtitle","badges"],"titleLines":1,"subtitleLines":1},
  progress: {"shape":"landscape","shows":["title","subtitle","progress","remaining"],"titleLines":1,"subtitleLines":1},
  episode: {"shape":"landscape","shows":["title","subtitle","synopsis","progress","watched"],"titleLines":1,"subtitleLines":1},
  square: {"shape":"square","shows":["title","subtitle"],"titleLines":2,"subtitleLines":1},
  album: {"shape":"square","shows":["title","subtitle"],"titleLines":2,"subtitleLines":1},
  circle: {"shape":"circle","shows":["title"],"titleLines":2,"subtitleLines":0},
  person: {"shape":"circle","shows":["title","subtitle","badges"],"titleLines":1,"subtitleLines":1,"badgeTones":{"Away":"warn","Offline":"muted","Online":"ok","Playing":"ok"}},
  book: {"shape":"poster","shows":["title","subtitle","progress"],"titleLines":2,"subtitleLines":1},
  game: {"shape":"poster","shows":["title","subtitle","badges"],"titleLines":1,"subtitleLines":1},
  case: {"shape":"poster","shows":["title","subtitle","badges"],"titleLines":1,"subtitleLines":1},
  cart: {"shape":"landscape","shows":["title","subtitle","badges"],"titleLines":1,"subtitleLines":1},
  spine: {"shape":"poster","shows":["badges"],"titleLines":0,"subtitleLines":0},
  photo: {"shape":"square","shows":[],"titleLines":0,"subtitleLines":0},
  channel: {"shape":"landscape","shows":["number","title","now","next","progress"],"titleLines":1,"subtitleLines":2},
  tile: {"shape":"landscape","shows":["title","count"],"titleLines":1,"subtitleLines":0},
  plate: {"shape":"poster","shows":["title","subtitle","badges"],"titleLines":2,"subtitleLines":1},
  block: {"shape":"landscape","shows":["title","subtitle"],"titleLines":2,"subtitleLines":1},
  logo: {"shape":"landscape","shows":["number","title"],"titleLines":1,"subtitleLines":0},
  chip: {"shape":"chip","shows":["title"],"titleLines":1,"subtitleLines":0},
}
