#!/usr/bin/env node
// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
//
// The changelog's Unreleased entries are kept one to a file in changes/unreleased/, so pull requests
// never write at the same place in CHANGELOG.md and never put each other into conflict.
//
//   node scripts/changelog.mjs                    prints the Unreleased section as it will read
//   node scripts/changelog.mjs --check            fails on a badly written entry, or on anything
//                                                 written into CHANGELOG.md's Unreleased section
//   node scripts/changelog.mjs --release <version> [--date YYYY-MM-DD]
//                                                 folds the entries into a dated section for the
//                                                 version, under Unreleased, and deletes their files
//
// An entry's file is named for its issue or pull request and what it is about
// (882-database-baseline.md). Its first line is its section, one of the words in SECTIONS. A line
// "Group: <title>" may follow, for entries that belong together under a bold title in their section
// ("Group: WittyTV on a phone (#160)"). The rest is the entry, one list item as the changelog writes
// them (changes/unreleased/README.md).
import { readFileSync, writeFileSync, readdirSync, unlinkSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

export const SECTIONS = ['Added', 'Changed', 'Fixed', 'Removed', 'Security']
export const PLACEHOLDER = 'Changes since the last release are kept one to a file in `changes/unreleased/` until the\n' +
  'release brings them here. `node scripts/changelog.mjs` shows them as they will read.'
const NAME = /^(?:(\d+)-)?[a-z0-9]+(?:-[a-z0-9]+)*\.md$/
const NOT_ENTRIES = new Set(['README.md'])

// parseEntry reads one entry's file; it throws, saying what is wrong, when the file isn't one entry.
export function parseEntry(name, text) {
  const bad = (why) => { throw new Error(`changes/unreleased/${name}: ${why}`) }
  const m = NAME.exec(name)
  if (!m) bad('name it for its issue or pull request and what it is about, in small letters and dashes: 882-database-baseline.md')
  const lines = text.replace(/\r\n/g, '\n').replace(/\n+$/, '').split('\n')
  const section = lines.shift()
  if (!SECTIONS.includes(section)) bad(`the first line is the section, one of ${SECTIONS.join(', ')}; it says "${section}"`)
  let group = ''
  if (lines[0]?.startsWith('Group:')) {
    group = lines.shift().slice('Group:'.length).trim()
    if (!group || group.includes('*')) bad('"Group:" is followed by the group\'s title, in plain words')
  }
  const first = group ? 3 : 2
  if (lines.length === 0 || !lines[0].startsWith('- ')) bad('after the section comes the entry, starting with "- "')
  for (const [i, line] of lines.entries()) {
    if (i === 0) continue
    if (line.trim() === '') bad('an entry has no blank lines')
    if (!line.startsWith('  ')) bad(`one entry a file: line ${i + first} doesn't continue the entry (indent it two spaces), or starts another`)
  }
  if (lines.some((l) => /\s$/.test(l))) bad('a line ends with spaces')
  return { name, number: m[1] ? Number(m[1]) : Infinity, section, group, text: lines.join('\n') }
}

// order: by section, then by issue or pull request number, then by name; the same whoever runs it.
export function order(entries) {
  return [...entries].sort((a, b) =>
    SECTIONS.indexOf(a.section) - SECTIONS.indexOf(b.section) || a.number - b.number || (a.name < b.name ? -1 : a.name > b.name ? 1 : 0))
}

// render is the body of a section: each section with entries under its own heading, the entries of
// no group first, then each group under its bold title, groups in the order of their first entry.
export function render(entries) {
  const out = []
  for (const s of SECTIONS) {
    const groups = new Map()
    for (const e of order(entries).filter((e) => e.section === s)) groups.set(e.group, [...(groups.get(e.group) || []), e.text])
    if (groups.size === 0) continue
    const parts = []
    if (groups.has('')) parts.push(groups.get('').join('\n'))
    for (const [g, texts] of groups) if (g) parts.push(`**${g}**\n\n${texts.join('\n')}`)
    out.push(`### ${s}\n\n${parts.join('\n\n')}\n`)
  }
  return out.join('\n')
}

// split finds the Unreleased section: what comes before its heading, its body, and the rest from the
// next version's heading on.
export function split(changelog) {
  const text = changelog.replace(/\r\n/g, '\n')
  const head = text.indexOf('\n## Unreleased\n')
  if (head < 0) throw new Error('CHANGELOG.md has no "## Unreleased" heading')
  const start = head + '\n## Unreleased\n'.length
  const next = text.indexOf('\n## ', start)
  const end = next < 0 ? text.length : next + 1
  return { before: text.slice(0, head + 1), body: text.slice(start, end), rest: text.slice(end) }
}

const unreleased = (body) => `## Unreleased\n\n${body.trim()}\n\n`

// release is the changelog with the entries in a section of their own for version.
export function release(changelog, entries, version, date) {
  if (!/^\d+\.\d+\.\d+(-[0-9A-Za-z.]+)?$/.test(version)) throw new Error(`"${version}" isn't a version (0.9.0-alpha)`)
  if (!/^\d{4}-\d{2}-\d{2}$/.test(date)) throw new Error(`"${date}" isn't a date (2026-12-01)`)
  if (entries.length === 0) throw new Error('changes/unreleased/ has no entries to release')
  const { before, body, rest } = split(changelog)
  if (body.trim() !== PLACEHOLDER) throw new Error('CHANGELOG.md\'s Unreleased section has been written into: move that into changes/unreleased/ first')
  if (rest.split('\n').includes(`## ${version}`)) throw new Error(`CHANGELOG.md already has a section for ${version}`)
  return before + unreleased(PLACEHOLDER) + `## ${version}\n\nReleased ${date}.\n\n${render(entries)}\n` + rest
}

export const FULL_CHANGELOG = 'https://github.com/wittywilla/WittyMediaServer/blob/master/CHANGELOG.md'

// forHelp is the changelog as the web app's Help carries it: the opening, Unreleased and the newest
// releases, with every older one left to the repository's copy. The whole history is too big to
// ship in the app (290 KB, 108 KB compressed by 0.9), and What's new only needs what's recent.
export function forHelp(changelog, releases = 2) {
  const text = changelog.replace(/\r\n/g, '\n')
  const heads = [...text.matchAll(/^## (.+)$/gm)].filter((m) => m[1] !== 'Unreleased')
  if (heads.length <= releases) return text
  return text.slice(0, heads[releases].index) +
    `## Older releases\n\nEvery release before ${heads[releases - 1][1]} is in [the full changelog](${FULL_CHANGELOG}).\n`
}

function readEntries(dir) {
  const entries = [], problems = []
  for (const name of readdirSync(dir).sort()) {
    if (NOT_ENTRIES.has(name)) continue
    try { entries.push(parseEntry(name, readFileSync(join(dir, name), 'utf8'))) } catch (e) { problems.push(e.message) }
  }
  return { entries, problems }
}

function main(args) {
  const root = join(dirname(fileURLToPath(import.meta.url)), '..')
  const dir = join(root, 'changes', 'unreleased')
  const file = join(root, 'CHANGELOG.md')
  const changelog = readFileSync(file, 'utf8')
  const { entries, problems } = readEntries(dir)
  const fail = (lines) => {
    for (const l of lines) console.error(process.env.GITHUB_ACTIONS ? `::error::${l}` : l)
    process.exit(1)
  }
  if (args[0] === '--check') {
    if (split(changelog).body.trim() !== PLACEHOLDER) {
      problems.push('CHANGELOG.md\'s Unreleased section is written into. Put the entry in a file of its own in changes/unreleased/ instead (changes/unreleased/README.md), and leave the section as it was')
    }
    if (problems.length) fail(problems)
    console.log(`${entries.length} entries in changes/unreleased/, and CHANGELOG.md's Unreleased section is untouched`)
  } else if (args[0] === '--release') {
    if (problems.length) fail(problems)
    const version = args[1] || ''
    const date = args[2] === '--date' ? args[3] || '' : new Date().toISOString().slice(0, 10)
    let next
    try { next = release(changelog, entries, version, date) } catch (e) { fail([e.message]) }
    writeFileSync(file, next)
    for (const e of entries) unlinkSync(join(dir, e.name))
    console.log(`CHANGELOG.md has a ${version} section with ${entries.length} entries, and their files are gone. Write its opening paragraph under "Released ${date}."`)
  } else if (args.length === 0) {
    if (problems.length) fail(problems)
    process.stdout.write(unreleased(render(entries) || 'Nothing yet.'))
  } else {
    console.error('usage: node scripts/changelog.mjs [--check | --release <version> [--date YYYY-MM-DD]]')
    process.exit(2)
  }
}

if (process.argv[1] && fileURLToPath(import.meta.url) === resolve(process.argv[1])) main(process.argv.slice(2))
