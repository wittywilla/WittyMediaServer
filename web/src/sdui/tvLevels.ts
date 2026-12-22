// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Copied from wittywilla/WittyMediaSDK: schemas/sdui/9/catalogue/tvLevels.json
// by web/scripts/sdui-sdk.mjs. Don't edit it: change the SDK, then run `node scripts/sdui-sdk.mjs --update` in web/.
// web/sdui-sdk.json says which commit it is from, and CI checks that it is the same.

export type TvLevel = 'full' | 'view' | 'desktopOnly'
export type TvScreen = { id: string; path: string; level: TvLevel; title: string; summary?: string }
export type TvPart = { id: string; level: TvLevel; title: string }

export const TV_LEVELS: { note: string; noteDesktop: string; screens: TvScreen[]; parts: TvPart[] } = {
  note: "To change this, use the WittyMediaClient app on a Windows or Mac computer, or a web browser.",
  noteDesktop: "Leave TV mode to change this.",
  screens: [
    {"id":"settings.libraries","path":"/settings/libraries","level":"desktopOnly","title":"Libraries","summary":"libraries"},
    {"id":"settings.pages","path":"/settings/pages/*","level":"desktopOnly","title":"Pages and menu"},
    {"id":"settings.metadata","path":"/settings/metadata","level":"desktopOnly","title":"Metadata agents","summary":"metadata"},
    {"id":"settings.playback","path":"/settings/playback","level":"view","title":"Playback"},
    {"id":"settings.channels","path":"/settings/channels/*","level":"desktopOnly","title":"Channels and tuners","summary":"channels"},
    {"id":"settings.transcoding","path":"/settings/transcoding","level":"desktopOnly","title":"Live transcoding","summary":"transcoding"},
    {"id":"settings.library-transcoding","path":"/settings/library-transcoding","level":"desktopOnly","title":"Library transcoding"},
    {"id":"settings.network","path":"/settings/network","level":"desktopOnly","title":"Network","summary":"network"},
    {"id":"settings.data-folder","path":"/settings/data-folder","level":"desktopOnly","title":"Data folder","summary":"data-folder"},
    {"id":"settings.remote","path":"/settings/remote","level":"desktopOnly","title":"Remote access","summary":"remote"},
    {"id":"settings.users","path":"/settings/users","level":"view","title":"Profiles"},
    {"id":"settings.security","path":"/settings/security","level":"view","title":"Sign-in and security"},
    {"id":"settings.sharing","path":"/settings/sharing","level":"view","title":"Sharing and photos"},
    {"id":"settings.logs","path":"/settings/logs","level":"desktopOnly","title":"WittyLog"},
    {"id":"settings.diagnoser","path":"/settings/diagnoser","level":"desktopOnly","title":"WittyDiagnoser"},
    {"id":"settings.modules","path":"/settings/modules/*","level":"desktopOnly","title":"Modules","summary":"modules"},
    {"id":"settings.backup","path":"/settings/backup","level":"desktopOnly","title":"Backup","summary":"backup"},
    {"id":"settings.repair","path":"/settings/repair","level":"desktopOnly","title":"Repair"},
    {"id":"settings.health","path":"/settings/health","level":"desktopOnly","title":"Library health","summary":"libraryhealth"},
    {"id":"settings.reset","path":"/settings/reset","level":"desktopOnly","title":"Reset"},
    {"id":"manage","path":"/manage/*","level":"desktopOnly","title":"Managing libraries","summary":"libraries"},
    {"id":"fix-matches","path":"/fix-matches","level":"desktopOnly","title":"Fix matches"},
    {"id":"markers","path":"/markers/:item","level":"desktopOnly","title":"Scenes and skips"},
    {"id":"canvas","path":"/canvas/:item","level":"desktopOnly","title":"Canvas"},
    {"id":"smart-list","path":"/smart-list","level":"desktopOnly","title":"Smart lists"},
    {"id":"settings.game-metadata","path":"/settings/game-metadata","level":"desktopOnly","title":"Game metadata"},
  ],
  parts: [
    {"id":"appearance.colours","level":"desktopOnly","title":"Making a theme"},
    {"id":"appearance.import","level":"desktopOnly","title":"Importing a theme"},
    {"id":"appearance.layout","level":"desktopOnly","title":"Editing the layout"},
    {"id":"appearance.brand","level":"desktopOnly","title":"Name and logo"},
    {"id":"appearance.engine-colours","level":"desktopOnly","title":"The server's colours"},
    {"id":"appearance.personal-colours","level":"desktopOnly","title":"Your colours"},
    {"id":"page.customise","level":"desktopOnly","title":"Customising a page"},
    {"id":"shell.editor","level":"desktopOnly","title":"Editing the layout"},
    {"id":"wittyinfo.editor","level":"desktopOnly","title":"Scenes and skips"},
    {"id":"player.quality-advanced","level":"desktopOnly","title":"Advanced quality"},
    {"id":"music.canvas-studio","level":"desktopOnly","title":"Canvas studio"},
    {"id":"karaoke.voice-advanced","level":"desktopOnly","title":"Advanced voice settings"},
    {"id":"app.layout-editor","level":"desktopOnly","title":"Editing the layout"},
    {"id":"app.brand-editor","level":"desktopOnly","title":"Name and logo"},
    {"id":"title.canvas","level":"desktopOnly","title":"Making a canvas"},
    {"id":"wittyplay.custom-cores","level":"desktopOnly","title":"Custom cores"},
    {"id":"wittyplay.picture-import","level":"desktopOnly","title":"Importing game pictures"},
  ],
}
