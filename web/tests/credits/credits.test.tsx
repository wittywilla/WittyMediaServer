// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The Credits section (cast and crew), drawn by React from the server's conformance fixtures as the
// app draws it. A show's page drew its crew as a scrollable list of names while the cast was cards;
// every part, on a film's page and a show's alike, is now a heading and one row of the same person
// cards, each a link to that person's page.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { renderToString } from 'react-dom/server'
import { MemoryRouter } from 'react-router-dom'
import { buildPage, type View } from '../../src/sdui/model'
import { Draw } from '../../src/sdui/render/components'
import { Ctx, type PageCtx } from '../../src/sdui/render/context'
import type { Document } from '../../src/sdui/types'
import { AppContext } from '../../src/state'

// Built into a folder of its own, so it is told where the fixtures are.
// The page's own server, as a browser tab on it has it: no other server, no one signed in.
const store = new Map<string, string>()
Object.assign(globalThis, {
  window: globalThis,
  localStorage: { getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => store.set(k, v), removeItem: (k: string) => store.delete(k) },
})

const fixtures = process.env.WMS_FIXTURES || join(dirname(fileURLToPath(import.meta.url)), '../../../pkg/sdui/conformance/fixtures')
const docOf = (name: string): Document => JSON.parse(readFileSync(join(fixtures, name + '.json'), 'utf8')).expected.document

function find(v: View, type: string): View | undefined {
  if (v.type === type) return v
  for (const c of v.children) { const hit = find(c, type); if (hit) return hit }
  return undefined
}

function draw(name: string) {
  const doc = docOf(name)
  const model = buildPage(doc)
  const credits = find(model.root, 'Credits')
  assert.ok(credits, `${name} has a Credits section`)
  const page: PageCtx = {
    doc, layout: model.layout, device: {} as PageCtx['device'], tv: false, touch: false, reducedMotion: true, pt: 1,
    act: () => {}, more: () => {}, busy: () => false, failed: () => false, setQuery: () => {}, columns: () => {}, menu: () => {},
  }
  const app = { libraries: [], user: null } as unknown as React.ContextType<typeof AppContext>
  const html = renderToString(<MemoryRouter><AppContext.Provider value={app}><Ctx.Provider value={page}><Draw view={credits} depth={1} /></Ctx.Provider></AppContext.Provider></MemoryRouter>)
  return { html, credits }
}

// Each part as drawn: its id, the label of its list, and the cards in it (where each goes, and its words).
function parts(html: string) {
  const out: { id: string; list: string; cards: { href: string; label: string }[] }[] = []
  const re = /data-credits-part="([^"]+)"([\s\S]*?)(?=data-credits-part=|<\/section>$)/g
  for (const m of html.matchAll(re)) {
    const body = m[2]
    const list = /role="list"[^>]*aria-label(?:ledby)?="([^"]*)"/.exec(body)?.[1] ?? ''
    const cards = [...body.matchAll(/<a [^>]*class="sdui-person"[^>]*>/g)].map((a) => ({
      href: /href="([^"]*)"/.exec(a[0])?.[1] ?? '',
      label: /aria-label="([^"]*)"/.exec(a[0])?.[1] ?? '',
    }))
    out.push({ id: m[1], list, cards })
  }
  return out
}

for (const name of ['detail-film-credits', 'detail-show']) {
  test(`${name}: every part of the cast and crew is a row of person cards, each opening that person's page`, () => {
    const { html, credits } = draw(name)
    const drawn = parts(html)
    const sent = new Set(credits.children.map((c) => String(c.node.props?.group)))
    assert.deepEqual(drawn.map((p) => p.id), [...new Set(credits.children.map((c) => String(c.node.props?.group)))], 'one part for each group sent, in order')
    assert.ok(sent.size > 1, `${name} has more than the cast, so the crew is drawn too`)
    for (const p of drawn) {
      const want = credits.children.filter((c) => c.node.props?.group === p.id)
      assert.equal(p.cards.length, want.length, `${p.id}: every person is a card`)
      assert.ok(p.list, `${p.id}: the row is a list with a name`)
      for (const [i, c] of p.cards.entries()) {
        assert.match(c.href, /^\/person\/\d+$/, `${p.id}: each card opens the person's page`)
        assert.ok(c.label.startsWith(String(want[i].node.props?.title)), `${p.id}: a card is labelled by the person's name`)
      }
    }
    // The old crew list (names in columns, a different shape from the cast) is gone.
    assert.doesNotMatch(html, /sdui-crew|sdui-dept/)
  })
}

test("a film's and a show's cast and crew are drawn with the same markup", () => {
  // The markup without its words, addresses and pictures (one person has a photo, another only initials).
  const shape = (html: string) => html.replace(/<img [^>]*\/>/g, '').replace(/>[^<]*</g, '><').replace(/ (?:href|aria-label|aria-labelledby|id|src|style|data-card-id|data-sdui-focus|data-credits-part|data-sdui-section|title)="[^"]*"/g, '')
  const film = parts(draw('detail-film-credits').html)
  const show = parts(draw('detail-show').html)
  const cardOf = (name: string, id: string) => {
    const html = draw(name).html
    return shape(/<a [^>]*class="sdui-person"[\s\S]*?<\/a>/.exec(html.slice(html.indexOf(`data-credits-part="${id}"`)))![0])
  }
  // The first crew card of each page is drawn exactly as the first cast card of the other.
  const filmCrew = film.find((p) => p.id !== 'cast')!.id
  const showCrew = show.find((p) => p.id !== 'cast')!.id
  assert.equal(cardOf('detail-film-credits', 'cast'), cardOf('detail-show', 'cast'))
  assert.equal(cardOf('detail-film-credits', filmCrew), cardOf('detail-show', showCrew))
  assert.equal(cardOf('detail-film-credits', 'cast'), cardOf('detail-film-credits', filmCrew))
})

test('a long cast and crew has a box to find someone; a short one does not', () => {
  const film = draw('detail-film-credits') // 39 people
  assert.match(film.html, /role="search"[^>]*>[\s\S]*?<input[^>]*type="search"[^>]*aria-label="Find in the cast and crew"/)
  assert.match(film.html, /role="status"/, 'what it finds is read out')
  assert.doesNotMatch(draw('detail-show').html, /type="search"/) // 12 people
})

test("a part's \"N more\" is a button that shows everyone, named for its part", () => {
  const { html } = draw('detail-film-credits')
  assert.match(html, /<button type="button" class="sdui-credits-more" aria-label="Show all of Cast">6 more<\/button>/)
})
