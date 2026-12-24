// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The renderer's layout step (model.ts) on SDUI 9 documents. The SDK's golden cases are drawn in a real browser by
// scripts/test-screens.mjs; here a few of them (src/sdui/fixtures, trimmed to their document, the pages' measures and
// the further pages of items) go through the layout step in node: every node gets its view, the measures come out as the
// case says, and every further page of items lands in its section as the spec says.
import test from 'node:test'
import assert from 'node:assert/strict'
import { readdirSync, readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { applyItems, buildPage, cardGap, cardLabel, contentWidth, creditGroups, creditLines, creditMatches, gridColumns, initials, moreOf, plainText, sectionGap, buttonsOf, withoutLaunch } from './model.ts'

const dir = fileURLToPath(new URL('./fixtures/', import.meta.url))
const files = readdirSync(dir).filter((f) => f.endsWith('.json')).sort()

function find(node, id) {
  if (node.id === id) return node
  for (const c of node.children || []) { const hit = find(c, id); if (hit) return hit }
  return null
}
const ids = (v) => [v.id, ...v.children.flatMap(ids)]
const nodeIds = (n) => [n.id, ...(n.children || []).flatMap(nodeIds)]

for (const file of files) {
  const fx = JSON.parse(readFileSync(dir + file, 'utf8'))
  const doc = fx.expected.document
  test(`golden case ${fx.id}: SDUI 9, every node drawn, the page measures as the case says`, () => {
    assert.equal(doc.version, 9)
    const page = buildPage(doc)
    assert.equal(page.title, fx.expected.page.title)
    assert.equal(page.layout.formFactor, fx.expected.page.formFactor)
    assert.equal(page.layout.breakpoint, fx.expected.page.breakpoint)
    assert.equal(contentWidth(page.layout), fx.expected.page.contentWidth)
    assert.equal(sectionGap(page.layout), fx.expected.page.sectionGap)
    assert.deepEqual(ids(page.root), nodeIds(doc.root), 'a view for every node, in the page\'s order')
  })

  for (const more of fx.expected.more || []) {
    test(`golden case ${fx.id}: the page of items after cursor ${more.cursor} of ${more.section} lands as the spec says`, () => {
      const section = find(doc.root, more.section)
      assert.ok(section, `section ${more.section}`)
      const before = (section.children || []).map((c) => c.id)
      const after = applyItems(section, more.answer)
      const sent = (more.answer.items || []).map((c) => c.id)
      assert.deepEqual(after.children.map((c) => c.id), more.answer.replace ? sent : [...before, ...sent])
      assert.equal(moreOf(after)?.url, more.answer.next, 'where the next page is')
    })
  }
}

test('a card is labelled by the parts its style shows, in the style\'s order', () => {
  const doc = JSON.parse(readFileSync(dir + 'library-films-tv.json', 'utf8')).expected.document
  const grid = find(doc.root, 'all')
  const card = grid.children[0]
  const view = buildPage(doc).root
  const drawn = (function walk(v) { return v.id === card.id ? v : v.children.map(walk).find(Boolean) })(view)
  assert.equal(drawn.label, cardLabel(card.props))
  assert.ok(drawn.label.startsWith(card.props.title))
  assert.equal(cardLabel({ style: 'poster', title: 'Film 1', subtitle: '1991', rank: 3 }), 'Number 3, Film 1, 1991')
  assert.equal(cardLabel({ style: 'photo', title: 'Photo 1' }), 'Photo 1', 'a photo\'s name is read, though not drawn')
})

test('the gaps follow the breakpoint', () => {
  const l = { formFactor: 'web', breakpoint: 'large', safeArea: { top: 0, right: 0, bottom: 0, left: 0 }, spacing: { xs: 4, s: 8, m: 16, l: 24 } }
  // A desk keeps 24 points free at each side, a phone 16.
  assert.deepEqual([cardGap(l), sectionGap(l), contentWidth(l)], [16, 24, 1392])
  const phone = { ...l, formFactor: 'phone', breakpoint: 'compact' }
  assert.deepEqual([cardGap(phone), sectionGap(phone), contentWidth(phone)], [12, 16, 358])
})

test('a deferred section takes its first page whole, and an empty answer takes it off the page', () => {
  const section = { type: 'Shelf', id: 'r', state: 'deferred', props: { title: 'Row', more: { url: '/a' } } }
  const filled = applyItems(section, { items: [{ type: 'Card', id: 'r:1' }], props: { title: 'Row', total: 1 } })
  assert.equal(filled.state, undefined)
  assert.equal(filled.props.more, undefined)
  assert.deepEqual(filled.children.map((c) => c.id), ['r:1'])
  assert.equal(applyItems(section, { state: 'empty' }), null)
  assert.equal(applyItems(section, { state: 'empty', props: { emptyText: 'Nothing yet' } }).state, 'empty')
})

test('a grid recomputes its columns when the window changes inside a breakpoint', () => {
  const l = { formFactor: 'web', breakpoint: 'large', spacing: { xs: 4, s: 8, m: 16, l: 24 }, text: {} }
  assert.equal(gridColumns(l, 180, 1408), 7)
  assert.equal(gridColumns(l, 180, 300), 2)
  assert.equal(gridColumns({ ...l, breakpoint: 'compact' }, 120, 358), 3)
  assert.equal(gridColumns({ ...l, formFactor: 'tv', focusEngine: true }, 250, 1760, 6), 6)
})

test('Markdown is read as plain text', () => {
  assert.equal(plainText('## Friday\nPick **one**. The [full list](/collections/12) is longer.'), 'Friday Pick one. The full list is longer.')
})

test('a person with no picture is shown by their initials', () => {
  assert.equal(initials('Ana Lima'), 'AL')
  assert.equal(initials('Zendaya'), 'Z')
  assert.equal(initials('Bong Joon-ho'), 'BH')
  assert.equal(initials('Robert Downey Jr.'), 'RJ')
  assert.equal(initials('Ève (voice)'), 'È')
  assert.equal(initials('渡辺 謙'), '渡謙')
})

test('a Credits section names its parts in order, with what was sent of each', () => {
  const p = { groups: [{ id: 'cast', label: 'Cast', role: 'cast', total: 26, shown: 20 }, { id: 'art', label: 'Art', role: 'crew', total: 8, shown: 6 }] }
  assert.deepEqual(creditGroups(p).map((g) => [g.id, g.role, g.shown, g.total]), [['cast', 'cast', 20, 26], ['art', 'crew', 6, 8]])
  assert.deepEqual(creditGroups({}), [], 'no groups sent')
  assert.equal(creditGroups({ groups: [{ id: 'x', label: 'Cast' }] })[0].total, 0, 'what is not sent is zero')
})


test('cast and crew: small parts share a line, a wide part has its own', () => {
  const parts = [{ id: 'cast', cards: 20 }, { id: 'writing', cards: 1 }, { id: 'production', cards: 6 }, { id: 'editing', cards: 1 }, { id: 'sound', cards: 1 }, { id: 'art', cards: 1 }, { id: 'crew', cards: 1 }]
  // 1350 points: 140-point cards 16 apart, 33 for a divider.
  assert.deepEqual(creditLines(parts, 1350, 140, 16, 33), [['cast'], ['writing', 'production', 'editing'], ['sound', 'art', 'crew']])
  // A narrow screen: each part on its own line.
  assert.deepEqual(creditLines(parts.slice(1, 4), 300, 140, 16, 33), [['writing'], ['production'], ['editing']])
  // Nothing measured yet (no width): a line each, as before.
  assert.deepEqual(creditLines(parts.slice(1, 3), 0, 140, 16, 33), [['writing'], ['production']])
  // A part with no cards takes no room.
  assert.deepEqual(creditLines([{ id: 'a', cards: 1 }, { id: 'b', cards: 0 }, { id: 'c', cards: 1 }], 1000, 140, 16, 33), [['a', 'c']])
})

test('cast and crew: the find box matches names and parts, any case or accent, every word', () => {
  assert.equal(creditMatches('Noël Wells', 'Ensign D\'Vana Tendi', 'noel'), true)
  assert.equal(creditMatches('Noël Wells', 'Ensign D\'Vana Tendi', 'TENDI'), true)
  assert.equal(creditMatches('Aaron Baiers', 'Producer', 'producer aaron'), true)
  assert.equal(creditMatches('Aaron Baiers', 'Producer', 'producer kim'), false)
  assert.equal(creditMatches('Ann Kim', 'Producer', '   '), true)
})

test('launch is left out: its button, its row, and the action of anything else', () => {
  const launch = { type: 'launch', params: { android: { package: 'com.example.one' } } }
  const go = { type: 'navigate', to: '/' }
  const card = { id: 'c', type: 'Card', action: launch }
  const root = { id: 'p', type: 'Page', children: [{ id: 'b', type: 'Button', action: launch }, { id: 'r', type: 'ListItem', action: launch }, { id: 'k', type: 'Button', action: go }, card] }
  const got = withoutLaunch(root)
  assert.deepEqual(got.children.map((c) => c.id), ['k', 'c'])
  assert.equal(got.children[1].action, undefined)
  assert.equal(card.action, launch)
  assert.equal(withoutLaunch(got), got)
  assert.deepEqual(buttonsOf([{ id: 'a', label: 'A', action: launch }, { id: 'z', label: 'Z', action: go }]).map((b) => b.id), ['z'])
})
