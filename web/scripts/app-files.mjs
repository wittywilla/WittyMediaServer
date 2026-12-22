// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Which of src's files the new app (src/app) is made of. The build keeps only their messages in the catalogues, and a test
// checks that none belongs to the old API.
import { existsSync, readFileSync, statSync } from 'node:fs'
import { dirname, resolve } from 'node:path'

const EXTENSIONS = ['.ts', '.tsx', '.js', '.mjs', '.json', '/index.ts', '/index.tsx']
const resolveFile = (from, spec) => {
  const base = resolve(dirname(from), spec)
  for (const candidate of [base, ...EXTENSIONS.map((e) => base + e)]) if (existsSync(candidate) && statSync(candidate).isFile()) return candidate
  return null
}

// import x from '…', import '…', export … from '…', import('…'): all of what a bundler would follow. Comments are removed
// first, so a path in a comment is not taken for an import. (import.meta.glob is the i18n's own catalogues, which are
// JSON and import nothing.)
const specifiers = (text) => {
  const code = text.replace(/\/\*[\s\S]*?\*\//g, '').replace(/(^|[^:'"`\\])\/\/.*$/gm, '$1')
  const found = []
  for (const m of code.matchAll(/\b(?:import|export)\s+(?:type\s+)?(?:[^'"`;]*?\sfrom\s+)?['"]([^'"]+)['"]/g)) found.push(m[1])
  for (const m of code.matchAll(/\bimport\(\s*['"]([^'"]+)['"]\s*\)/g)) found.push(m[1])
  return found
}

/** Every file reached from the entry, with the file that first reached it. */
export function walk(start) {
  const reached = new Map([[start, null]])
  const todo = [start]
  while (todo.length) {
    const file = todo.pop()
    if (!/\.(tsx?|m?js)$/.test(file)) continue
    for (const spec of specifiers(readFileSync(file, 'utf8'))) {
      if (!spec.startsWith('.')) continue // a package
      // A query (?url, ?raw) says how to import the file, not which one.
      const to = resolveFile(file, spec.split('?')[0])
      if (!to) throw new Error(`${file} imports ${spec}, which is not there`)
      if (reached.has(to)) continue
      reached.set(to, file)
      todo.push(to)
    }
  }
  return reached
}
