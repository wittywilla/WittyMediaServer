// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The web app's copies of what WittyMediaSDK generates for SDUI: the TypeScript types (src/sdui/screens.ts) and the
// table of card styles (src/sdui/cardStyles.ts), the icons' shapes (src/sdui/iconPaths.ts), and the one Inter every app
// measures and draws with (public/fonts/Inter.woff2, with its licence). Nobody edits the copies. web/sdui-sdk.json says which commit they
// are from, and the golden cases (test-screens.mjs) are read from the same commit.
//
//   node scripts/sdui-sdk.mjs --check            fails when a copy isn't what that commit has
//   node scripts/sdui-sdk.mjs --check --latest   also fails when the branch has moved on to something different
//   node scripts/sdui-sdk.mjs --update           copies the branch's latest, and writes its commit down
//
// WITTY_MODULE=<a WittyMediaSDK checkout> reads that checkout instead of GitHub; its HEAD then stands for the branch.
import { execFileSync } from 'node:child_process'
import { readFileSync, writeFileSync } from 'node:fs'
import { basename, dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const web = join(dirname(fileURLToPath(import.meta.url)), '..')
const pinFile = join(web, 'sdui-sdk.json')
export const pin = JSON.parse(readFileSync(pinFile, 'utf8'))
export const typesFile = join(web, 'src/sdui/screens.ts')
export const stylesFile = join(web, 'src/sdui/cardStyles.ts')
export const iconsFile = join(web, 'src/sdui/iconPaths.ts')
export const menuFile = join(web, 'src/sdui/settingsMenu.ts')
// The font, byte for byte, with its licence: the frame measures text with the same letters the Rust apps draw.
export const fontFiles = [[pin.font, join(web, 'public/fonts/Inter.woff2')], [pin.fontLicence, join(web, 'public/fonts/Inter-OFL.txt')],
  // A guide's own typefaces, fetched only by a page that uses them.
  ...pin.guideFonts.map((from) => [from, join(web, 'public/fonts', from.endsWith('.txt') ? 'Witty-guide-OFL.txt' : 'Witty-' + basename(from))])]

const local = process.env.WITTY_MODULE || ''
const git = (...args) => execFileSync('git', ['-C', local, ...args], { encoding: 'utf8', maxBuffer: 64 << 20 })

async function bytes(commit, path) {
  if (local) return execFileSync('git', ['-C', local, 'show', `${commit}:${path}`], { maxBuffer: 64 << 20 })
  const r = await fetch(`https://raw.githubusercontent.com/${pin.repository}/${commit}/${path}`)
  if (!r.ok) throw new Error(`${pin.repository} ${path} at ${commit}: ${r.status}`)
  return Buffer.from(await r.arrayBuffer())
}

async function read(commit, path) {
  if (local) return git('show', `${commit}:${path}`)
  const r = await fetch(`https://raw.githubusercontent.com/${pin.repository}/${commit}/${path}`)
  if (!r.ok) throw new Error(`${pin.repository} ${path} at ${commit}: ${r.status}`)
  return r.text()
}

// The branch's last commit.
function head() {
  if (local) return git('rev-parse', 'HEAD').trim()
  const line = execFileSync('git', ['ls-remote', `https://github.com/${pin.repository}`, `refs/heads/${pin.branch}`], { encoding: 'utf8' })
  const commit = line.split(/\s/)[0]
  if (!commit) throw new Error(`${pin.repository} has no branch ${pin.branch}`)
  return commit
}

const from = (path) => `// Copied from ${pin.repository}: ${path}
// by web/scripts/sdui-sdk.mjs. Don't edit it: change the SDK, then run \`node scripts/sdui-sdk.mjs --update\` in web/.
// web/sdui-sdk.json says which commit it is from, and CI checks that it is the same.
`

// The generated file as it is, under a note of where it is from.
const typesOf = async (commit) => from(pin.types) + await read(commit, pin.types)

// The part of each card style an app draws by, as a table.
async function stylesOf(commit) {
  const rows = JSON.parse(await read(commit, pin.cardStyles)).map((s) => `  ${s.style}: ${JSON.stringify({
    shape: s.shape, shows: s.shows ?? [], titleLines: s.titleLines, subtitleLines: s.subtitleLines, ...(s.badgeTones ? { badgeTones: s.badgeTones } : {}),
  })},`)
  return `// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
${from(pin.cardStyles)}
/** What a card of one style shows, in reading order, and how many lines its title and subtitle may take. */
export type CardStyle = { shape: string; shows: string[]; titleLines: number; subtitleLines: number; badgeTones?: Record<string, string> }

export const CARD_STYLES: Record<string, CardStyle> = {
${rows.join('\n')}
}
`
}

// The built-in icons: one path each, on the catalogue's square.
async function iconsOf(commit) {
  const c = JSON.parse(await read(commit, pin.icons))
  return `// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
${from(pin.icons)}// ${c.licence}

/** The side of the square every icon is drawn on. */
export const ICON_BOX = ${c.viewBox}

/** Each built-in icon's shape, as an SVG path on ICON_BOX. */
export const ICON_PATHS = {
${c.icons.map((i) => `  ${JSON.stringify(i.name)}: ${JSON.stringify(i.path)},`).join('\n')}
} as const

export type IconName = keyof typeof ICON_PATHS
`
}

// The settings menu every app draws: its groups, rows, words, icons and conditions. Each app shows the rows it can open.
async function menuOf(commit) {
  const c = JSON.parse(await read(commit, pin.settingsMenu))
  const row = (r) => JSON.stringify({ id: r.id, key: r.key, title: r.title, icon: r.icon?.web || '', tint: r.tint || '', native: r.native, path: r.path, when: r.when, value: r.value, summary: r.summary, part: r.part, sdui: r.sdui })
  return `// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
${from(pin.settingsMenu)}
/** One row of the settings menu. \`native\` names a screen an app may have of its own; \`path\` is the page it opens otherwise. */
export type MenuRow = { id: string; key: string; title: string; icon: string; tint: string; native?: string; path?: string; when?: string[]; value?: string; summary?: string; part?: string; sdui?: boolean }
export type MenuGroup = { id: string; key: string; title: string; rows: MenuRow[] }

export const SETTINGS_MENU: MenuGroup[] = [
${c.groups.map((g) => `  { id: ${JSON.stringify(g.id)}, key: ${JSON.stringify(g.key)}, title: ${JSON.stringify(g.title)}, rows: [\n${g.rows.map((r) => '    ' + row(r) + ',').join('\n')}\n  ] },`).join('\n')}
]
`
}

// wrong: what is out of date, in words. Empty when everything is as that commit has it.
export async function wrong(commit = pin.commit) {
  const out = []
  if (readFileSync(typesFile, 'utf8') !== await typesOf(commit)) out.push(`src/sdui/screens.ts isn't ${pin.types} at ${commit.slice(0, 9)}`)
  if (readFileSync(stylesFile, 'utf8') !== await stylesOf(commit)) out.push(`src/sdui/cardStyles.ts isn't ${pin.cardStyles} at ${commit.slice(0, 9)}`)
  if (readFileSync(iconsFile, 'utf8') !== await iconsOf(commit)) out.push(`src/sdui/iconPaths.ts isn't ${pin.icons} at ${commit.slice(0, 9)}`)
  let menu = ''
  try { menu = readFileSync(menuFile, 'utf8') } catch { /* missing */ }
  if (menu !== await menuOf(commit)) out.push(`src/sdui/settingsMenu.ts isn't ${pin.settingsMenu} at ${commit.slice(0, 9)}`)
  for (const [from, to] of fontFiles) {
    let have = null
    try { have = readFileSync(to) } catch { /* missing */ }
    if (!have || !have.equals(await bytes(commit, from))) out.push(`${to.slice(web.length + 1)} isn't ${from} at ${commit.slice(0, 9)}`)
  }
  return out
}

async function main(args) {
  if (args.includes('--update')) {
    const commit = head()
    writeFileSync(typesFile, await typesOf(commit))
    writeFileSync(stylesFile, await stylesOf(commit))
    writeFileSync(iconsFile, await iconsOf(commit))
    writeFileSync(menuFile, await menuOf(commit))
    for (const [from, to] of fontFiles) writeFileSync(to, await bytes(commit, from))
    writeFileSync(pinFile, JSON.stringify({ ...pin, commit }, null, 2) + '\n')
    console.log(`SDUI types, card styles, icons and fonts copied from ${pin.repository} ${commit.slice(0, 9)}`)
    return 0
  }
  // --write: the copies as the pinned commit has them, after this script learned to copy something more.
  if (args.includes('--write')) { writeFileSync(menuFile, await menuOf(pin.commit)); console.log('src/sdui/settingsMenu.ts written from ' + pin.commit.slice(0, 9)); return 0 }
  if (!args.includes('--check')) { console.error('usage: node scripts/sdui-sdk.mjs --check [--latest] | --update | --write'); return 2 }
  const bad = await wrong()
  if (args.includes('--latest')) { const now = head(); if (now !== pin.commit) bad.push(...(await wrong(now)).map((x) => `${x}, the latest on ${pin.branch}`)) }
  if (bad.length) { console.error(`${bad.join('\n')}\nRun: node scripts/sdui-sdk.mjs --update`); return 1 }
  console.log(`SDUI types, card styles, icons and fonts are ${pin.repository}'s at ${pin.commit.slice(0, 9)}`)
  return 0
}

if (process.argv[1] === fileURLToPath(import.meta.url)) process.exitCode = await main(process.argv.slice(2))
