// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Copied from wittywilla/WittyMediaSDK: schemas/sdui/9/catalogue/settingsMenu.json
// by web/scripts/sdui-sdk.mjs. Don't edit it: change the SDK, then run `node scripts/sdui-sdk.mjs --update` in web/.
// web/sdui-sdk.json says which commit it is from, and CI checks that it is the same.

/** One row of the settings menu. `native` names a screen an app may have of its own; `path` is the page it opens otherwise. */
export type MenuRow = { id: string; key: string; title: string; icon: string; tint: string; native?: string; path?: string; when?: string[]; value?: string; summary?: string; part?: string; sdui?: boolean }
export type MenuGroup = { id: string; key: string; title: string; rows: MenuRow[] }

export const SETTINGS_MENU: MenuGroup[] = [
  { id: "account", key: "groupAccount", title: "Account", rows: [
    {"id":"names","key":"rowNames","title":"Name and username","icon":"Person","tint":"#0a6fb8","native":"names","path":"/settings/users","value":"name"},
    {"id":"password","key":"rowPassword","title":"Password","icon":"Key","tint":"#3e5bd0","native":"password","path":"/settings/users#your-account","when":["adult"]},
    {"id":"twoStep","key":"rowTwoStep","title":"Two-step sign-in","icon":"Shield","tint":"#2e7d3c","native":"twoStep","path":"/settings/security","when":["adult","twoStep"],"value":"twoStep"},
    {"id":"devices","key":"rowDevices","title":"Your devices","icon":"Devices","tint":"#7f46b8","native":"devices","path":"/settings/security","value":"devices"},
  ] },
  { id: "household", key: "groupHousehold", title: "Household", rows: [
    {"id":"signInTv","key":"rowSignInTv","title":"Sign in a TV","icon":"Tv","tint":"#bd2f85","native":"signInTv","path":"/pair","when":["adult","notTv"]},
    {"id":"connectDevice","key":"rowConnectDevice","title":"Connect a device","icon":"Link","tint":"#0a6fb8","path":"/away","when":["adult","notTv"]},
    {"id":"profiles","key":"rowProfiles","title":"Profiles and parental limits","icon":"Users","tint":"#b8500d","native":"profiles","path":"/settings/users","when":["adult"]},
  ] },
  { id: "yours", key: "groupYours", title: "Yours", rows: [
    {"id":"yourYear","key":"rowYourYear","title":"Your year","icon":"Sparkles","tint":"#c9302f","path":"/review"},
    {"id":"collections","key":"rowCollections","title":"Collections and playlists","icon":"Stack","tint":"#0e7c6f","path":"/collections"},
    {"id":"quality","key":"rowQuality","title":"Video quality","icon":"Tune","tint":"#3e5bd0","path":"/settings/quality"},
    {"id":"shareLinks","key":"rowShareLinks","title":"Share links","icon":"Link","tint":"#0a6fb8","path":"/settings/sharing","when":["notOff:sharing"]},
    {"id":"activity","key":"rowActivity","title":"Activity","icon":"Activity","tint":"#99690a","path":"/settings/activity","when":["notOff:activity"]},
    {"id":"notifications","key":"rowNotifications","title":"Notifications","icon":"Bell","tint":"#99690a","path":"/settings/notifications"},
    {"id":"gameSettings","key":"rowGameSettings","title":"Game settings","icon":"Gamepad","tint":"#7f46b8","path":"/settings/games","when":["games","notOff:games"]},
    {"id":"controllers","key":"rowControllers","title":"Controllers","icon":"Gamepad","tint":"#3e5bd0","path":"/controllers","when":["games","notOff:games"]},
    {"id":"remoteControl","key":"rowRemoteControl","title":"Remote control","icon":"Remote","tint":"#3e5bd0","native":"remoteControl","path":"/settings/sharing#play-on-other-devices","when":["remote","notOff:remoteControl"]},
    {"id":"watchParty","key":"rowWatchParty","title":"Watch party","icon":"Users","tint":"#bd2f85","native":"watchParty","path":"/settings/sharing#watch-parties","when":["parties","notOff:syncplay"]},
  ] },
  { id: "modules", key: "groupModules", title: "Modules", rows: [
    {"id":"moduleSettings","key":"rowModuleSettings","title":"Module settings","icon":"Plug","tint":"#7f46b8","native":"modules","path":"/settings/module-settings","when":["moduleSettings"]},
    {"id":"moduleStore","key":"rowModuleStore","title":"Module store","icon":"Download","tint":"#7f46b8","path":"/settings/modules","when":["admin"],"summary":"modules"},
    {"id":"moduleChannels","key":"rowModuleChannels","title":"Module channels","icon":"RefreshCw","tint":"#7f46b8","path":"/manage/channels","when":["admin"],"sdui":true},
  ] },
  { id: "device", key: "groupDevice", title: "On this device", rows: [
    {"id":"look","key":"rowLayout","title":"Layout","icon":"Sidebar","tint":"#0e7c6f","native":"look","path":"/settings/appearance#look","when":["looks"]},
    {"id":"editLayout","key":"rowEditLayout","title":"Edit layout","icon":"Edit","tint":"#7f46b8","native":"editLayout","path":"/settings/appearance#look","when":["layoutEditor"],"part":"app.layout-editor"},
    {"id":"theme","key":"rowTheme","title":"Theme","icon":"Palette","tint":"#0e7c6f","native":"theme","path":"/settings/appearance#theme","value":"theme"},
    {"id":"topMenu","key":"rowTopMenu","title":"Top menu","icon":"Sidebar","tint":"#bd2f85","native":"topMenu","when":["tv","app"],"value":"topMenu"},
    {"id":"servers","key":"rowServers","title":"Servers on this device","icon":"Server","tint":"#5d6474","native":"servers","when":["servers"],"value":"servers"},
    {"id":"away","key":"rowAway","title":"Away from home","icon":"Globe","tint":"#0a6fb8","native":"away","when":["fromAway"],"value":"away"},
    {"id":"playingHere","key":"rowPlayingHere","title":"Playing on this device","icon":"Play","tint":"#3e5bd0","native":"playingHere","path":"/settings/appearance#player"},
  ] },
  { id: "server", key: "groupServer", title: "Server", rows: [
    {"id":"general","key":"rowGeneral","title":"General","icon":"Settings","tint":"#5d6474","path":"/settings/general","when":["admin"]},
    {"id":"libraries","key":"rowLibraries","title":"Libraries","icon":"Library","tint":"#5d6474","path":"/manage/libraries","when":["admin"],"summary":"libraries","sdui":true},
    {"id":"pages","key":"rowPages","title":"Pages and menu","icon":"Sidebar","tint":"#5d6474","path":"/settings/pages","when":["admin"]},
    {"id":"metadata","key":"rowMetadata","title":"Metadata and artwork","icon":"Image","tint":"#5d6474","path":"/settings/metadata","when":["admin"],"summary":"metadata"},
    {"id":"fixMatches","key":"rowFixMatches","title":"Fix matches","icon":"Wand","tint":"#5d6474","path":"/fix-matches","when":["admin"]},
    {"id":"language","key":"rowLanguage","title":"Language and region","icon":"Globe","tint":"#5d6474","path":"/settings/language","when":["admin"]},
    {"id":"playback","key":"rowPlayback","title":"Playback and discs","icon":"Play","tint":"#5d6474","path":"/settings/playback","when":["admin"]},
    {"id":"liveTv","key":"rowLiveTv","title":"Live TV and tuners","icon":"Channels","tint":"#5d6474","path":"/settings/channels","when":["admin"],"summary":"channels"},
    {"id":"gaming","key":"rowGaming","title":"Consoles and cores","icon":"Gamepad","tint":"#5d6474","path":"/settings/gaming","when":["admin"]},
    {"id":"gamePcs","key":"rowGamePcs","title":"Game PCs","icon":"Devices","tint":"#5d6474","path":"/settings/couch","when":["admin"]},
    {"id":"transcoding","key":"rowTranscoding","title":"Live transcoding","icon":"Bolt","tint":"#5d6474","path":"/settings/transcoding","when":["admin"],"summary":"transcoding"},
    {"id":"libraryTranscoding","key":"rowLibraryTranscoding","title":"Library transcoding","icon":"Refresh","tint":"#5d6474","path":"/settings/library-transcoding","when":["admin"]},
    {"id":"formats","key":"rowFormats","title":"File formats","icon":"File","tint":"#5d6474","path":"/settings/formats","when":["admin"]},
    {"id":"tasks","key":"rowTasks","title":"Scheduled tasks","icon":"Clock","tint":"#5d6474","path":"/settings/tasks","when":["admin"]},
    {"id":"network","key":"rowNetwork","title":"Network","icon":"Network","tint":"#5d6474","path":"/settings/network","when":["admin"],"summary":"network"},
    {"id":"dataFolder","key":"rowDataFolder","title":"Data folder","icon":"Drive","tint":"#5d6474","path":"/settings/data-folder","when":["admin"],"summary":"data-folder"},
    {"id":"remote","key":"rowRemote","title":"Remote access","icon":"Globe","tint":"#5d6474","path":"/settings/remote","when":["admin"],"summary":"remote"},
    {"id":"nameAndLogo","key":"rowNameAndLogo","title":"Name and logo","icon":"Brush","tint":"#7f46b8","native":"nameAndLogo","path":"/settings/appearance#name","when":["admin"],"part":"app.brand-editor"},
    {"id":"appearance","key":"rowAppearance","title":"Appearance and branding","icon":"Palette","tint":"#5d6474","path":"/settings/appearance","when":["admin"]},
    {"id":"wittyRigs","key":"rowWittyRigs","title":"WittyRigs","icon":"Server","tint":"#5d6474","path":"/settings/wittyrigs","when":["admin"]},
  ] },
  { id: "maintenance", key: "groupMaintenance", title: "Maintenance", rows: [
    {"id":"logs","key":"rowLogs","title":"WittyLog","icon":"File","tint":"#5d6474","path":"/settings/logs","when":["admin"]},
    {"id":"diagnoser","key":"rowDiagnoser","title":"WittyDiagnoser","icon":"Tune","tint":"#5d6474","path":"/settings/diagnoser","when":["admin"]},
    {"id":"backup","key":"rowBackup","title":"Backup","icon":"Download","tint":"#5d6474","path":"/settings/backup","when":["admin"],"summary":"backup"},
    {"id":"repair","key":"rowRepair","title":"Repair","icon":"Wrench","tint":"#5d6474","path":"/settings/repair","when":["admin"]},
    {"id":"reset","key":"rowReset","title":"Reset","icon":"Refresh","tint":"danger","path":"/settings/reset","when":["admin"]},
  ] },
  { id: "help", key: "groupHelp", title: "Help and about", rows: [
    {"id":"help","key":"rowHelp","title":"Help","icon":"Help","tint":"#99690a","path":"/help"},
    {"id":"aboutServer","key":"rowAboutServer","title":"About this server","icon":"Info","tint":"#5d6474","path":"/settings/about","value":"version"},
    {"id":"legal","key":"rowLegal","title":"Legal","icon":"Shield","tint":"#5d6474","path":"/legal"},
    {"id":"licences","key":"rowLicences","title":"Licences","icon":"Book","tint":"#5d6474","native":"licences","path":"/settings/about#licenses"},
    {"id":"appLog","key":"rowAppLog","title":"This app's log","icon":"File","tint":"#5d6474","native":"appLog","when":["app"]},
  ] },
]
