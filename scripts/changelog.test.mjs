// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync, readdirSync } from 'node:fs'
import { parseEntry, order, render, split, release, forHelp, FULL_CHANGELOG, PLACEHOLDER } from './changelog.mjs'

const entry = (name, section, text) => parseEntry(name, `${section}\n${text}\n`)

test('an entry is its section, then one list item', () => {
  const e = parseEntry('882-database-baseline.md', 'Changed\r\n- **One baseline.** The database\r\n  starts again.\r\n\r\n')
  assert.deepEqual(e, { name: '882-database-baseline.md', number: 882, section: 'Changed', group: '', text: '- **One baseline.** The database\n  starts again.' })
  assert.equal(parseEntry('copy-report.md', 'Added\n- **Copy.**\n').number, Infinity)
})

test('a badly written entry says what is wrong', () => {
  const bad = [
    ['Fix.md', 'Fixed\n- x', /name it/],
    ['1-a.txt', 'Fixed\n- x', /name it/],
    ['1-a.md', 'fixed\n- x', /first line is the section/],
    ['1-a.md', 'Fixed\n', /starting with "- "/],
    ['1-a.md', 'Fixed\nA paragraph', /starting with "- "/],
    ['1-a.md', 'Fixed\n- one\n- two', /one entry a file/],
    ['1-a.md', 'Fixed\n- one\n\n  more', /no blank lines/],
    ['1-a.md', 'Fixed\n- one\n### Heading', /one entry a file/],
    ['1-a.md', 'Fixed\n- one \n  two', /ends with spaces/],
    ['1-a.md', 'Fixed\nGroup:\n- one', /group's title/],
    ['1-a.md', 'Fixed\nGroup: **Bold**\n- one', /group's title/],
    ['1-a.md', 'Fixed\nGroup: TV\n- one\nmore', /line 4/],
  ]
  for (const [name, text, why] of bad) assert.throws(() => parseEntry(name, text), why, `${name}: ${JSON.stringify(text)}`)
})

test('entries keep one order: section, number, then name', () => {
  const es = [entry('b.md', 'Fixed', '- b'), entry('900-z.md', 'Fixed', '- z'), entry('12-y.md', 'Fixed', '- y'),
    entry('a.md', 'Fixed', '- a'), entry('5-s.md', 'Security', '- s'), entry('7-n.md', 'Added', '- n')]
  assert.deepEqual(order(es).map((e) => e.name), ['7-n.md', '12-y.md', '900-z.md', 'a.md', 'b.md', '5-s.md'])
  assert.deepEqual(order(es), order([...es].reverse()))
  assert.equal(render(es), '### Added\n\n- n\n\n### Fixed\n\n- y\n- z\n- a\n- b\n\n### Security\n\n- s\n')
})

test('entries of a group come together under its title, after those of none', () => {
  const es = [entry('9-tv-b.md', 'Fixed', 'Group: WittyTV on a phone (#160)\n- tv b'), entry('3-x.md', 'Fixed', '- x'),
    entry('2-tv-a.md', 'Fixed', 'Group: WittyTV on a phone (#160)\n- tv a'), entry('5-slow.md', 'Fixed', 'Group: Slow servers\n- slow'),
    entry('1-new.md', 'Added', 'Group: Slow servers\n- new')]
  assert.equal(es[0].group, 'WittyTV on a phone (#160)')
  assert.equal(render(es), '### Added\n\n**Slow servers**\n\n- new\n\n' +
    '### Fixed\n\n- x\n\n**WittyTV on a phone (#160)**\n\n- tv a\n- tv b\n\n**Slow servers**\n\n- slow\n')
})

const log = `# Changelog\n\nIntro.\n\n## Unreleased\n\n${PLACEHOLDER}\n\n## 0.8.6-alpha\n\nReleased 2026-11-25.\n\n- old\n`

test('a release folds the entries into a dated section under Unreleased', () => {
  const out = release(log, [entry('3-c.md', 'Fixed', '- c'), entry('1-a.md', 'Added', '- a')], '0.9.0-alpha', '2026-12-01')
  assert.equal(out, `# Changelog\n\nIntro.\n\n## Unreleased\n\n${PLACEHOLDER}\n\n## 0.9.0-alpha\n\nReleased 2026-12-01.\n\n` +
    '### Added\n\n- a\n\n### Fixed\n\n- c\n\n## 0.8.6-alpha\n\nReleased 2026-11-25.\n\n- old\n')
  assert.equal(split(out).body.trim(), PLACEHOLDER)
})

test('a release refuses what would lose or repeat something', () => {
  const one = [entry('1-a.md', 'Added', '- a')]
  assert.throws(() => release(log, [], '0.9.0-alpha', '2026-12-01'), /no entries/)
  assert.throws(() => release(log, one, '0.8.6-alpha', '2026-12-01'), /already has a section/)
  assert.throws(() => release(log, one, 'next', '2026-12-01'), /isn't a version/)
  assert.throws(() => release(log, one, '0.9.0-alpha', 'today'), /isn't a date/)
  assert.throws(() => release(log.replace(PLACEHOLDER, '- written in by hand'), one, '0.9.0-alpha', '2026-12-01'), /written into/)
})

test('Help carries the newest releases, and links to the rest', () => {
  const long = `# Changelog\n\nIntro.\n\n## Unreleased\n\nSoon.\n\n## 3.0\n\n- c\n\n## 2.0\n\n- b\n\n## 1.0\n\n- a\n`
  assert.equal(forHelp(long), `# Changelog\n\nIntro.\n\n## Unreleased\n\nSoon.\n\n## 3.0\n\n- c\n\n## 2.0\n\n- b\n\n` +
    `## Older releases\n\nEvery release before 2.0 is in [the full changelog](${FULL_CHANGELOG}).\n`)
  assert.equal(forHelp(long, 3), long)
})

test("the repository's own entries and changelog pass", () => {
  const dir = new URL('../changes/unreleased/', import.meta.url)
  for (const name of readdirSync(dir)) if (name !== 'README.md') parseEntry(name, readFileSync(new URL(name, dir), 'utf8'))
  assert.equal(split(readFileSync(new URL('../CHANGELOG.md', import.meta.url), 'utf8')).body.trim(), PLACEHOLDER)
})
