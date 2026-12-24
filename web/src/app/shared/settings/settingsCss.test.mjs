// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import test from 'node:test'
import assert from 'node:assert/strict'
import { readdirSync, readFileSync } from 'node:fs'
import { dirname, join, relative, resolve, sep } from 'node:path'
import { fileURLToPath } from 'node:url'

// A stylesheet imported only by files under app/settings loads with Settings only. A class in it
// that a page elsewhere uses would look right there only after Settings had been opened, so every
// selector in it has to name a class that no file outside app/settings uses.
const src = fileURLToPath(new URL('../../../', import.meta.url))
const inside = (f) => relative(src, f).split(sep).join('/').startsWith('app/settings/')

function files(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((f) => (f.isDirectory() ? files(join(dir, f.name)) : /\.(tsx?|mjs)$/.test(f.name) && !f.name.endsWith('.test.mjs') ? [join(dir, f.name)] : []))
}

test('what only Settings loads is used only by Settings', () => {
  const code = files(src).map((f) => [f, readFileSync(f, 'utf8')])
  const importers = new Map()
  for (const [f, text] of code) {
    for (const [, spec] of text.matchAll(/import\s+'(\.[^']+\.css)'/g)) {
      const sheet = resolve(dirname(f), spec)
      importers.set(sheet, [...(importers.get(sheet) ?? []), f])
    }
  }
  const outside = code.filter(([f]) => !inside(f)).map(([, text]) => text).join('\n')
  const used = (c) => new RegExp('(^|[^\\w-])' + c + '($|[^\\w-])').test(outside)
  let checked = 0
  const wrong = []
  for (const [sheet, by] of importers) {
    if (!by.every(inside)) continue
    const css = readFileSync(sheet, 'utf8').replace(/\/\*[\s\S]*?\*\//g, '')
    const rules = [...css.matchAll(/([^{}]+)\{[^{}]*\}/g)].map((m) => m[1].trim()).filter((h) => !h.startsWith('@') && !/^(?:from|to|[\d.%,\s]+)$/.test(h))
    checked += rules.length
    for (const head of rules) {
      for (const sel of head.split(',')) {
        const classes = [...sel.matchAll(/\.([a-zA-Z][\w-]*)/g)].map((m) => m[1])
        if (!classes.some((c) => !used(c))) wrong.push(`${relative(src, sheet)}: ${sel.trim()}`)
      }
    }
  }
  assert.ok(checked > 100)
  assert.deepEqual(wrong, [], 'these style something used outside Settings: move each rule to a stylesheet that is loaded there')
})
