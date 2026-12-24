// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'

const read = (p) => readFileSync(new URL(p, import.meta.url), 'utf8')

// The settings menu names its icons for each platform; one the web lacks was drawn as a plain "i" and nobody noticed.
test('every icon the settings menu asks the web for is one it has', () => {
  const have = new Set([...read('../../icons.tsx').matchAll(/export (?:const|function) Icon(\w+)/g)].map((m) => m[1]))
  const asked = [...read('../../sdui/settingsMenu.ts').matchAll(/["']?web["']?:\s*["'](\w+)["']/g)].map((m) => m[1])
  assert.ok(asked.length > 20, 'the menu was read')
  assert.deepEqual([...new Set(asked)].filter((n) => !have.has(n)), [])
})
