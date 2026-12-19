// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// No other product is named in the repository: not in code, words, translations, docs, the changelog or file names.
// Something the server can work with goes by what it does ("transcode manager"). The names are kept here base64-encoded,
// so this file doesn't name them either: add one by its base64. Go files are left out; they go with the Go server.
//   node scripts/no-product-names.mjs     (CI: rust.yml, checks)
import { execFileSync } from 'node:child_process'
import { readFileSync } from 'node:fs'

const NAMES = ['dGRhcnI='].map((b) => Buffer.from(b, 'base64').toString('utf8').trim())
const words = NAMES.map((n) => new RegExp(n, 'i'))

const root = execFileSync('git', ['rev-parse', '--show-toplevel'], { encoding: 'utf8' }).trim()
const files = execFileSync('git', ['ls-files', '-z'], { cwd: root, encoding: 'utf8' }).split('\0').filter((f) => f && !f.endsWith('.go'))

const found = []
for (const f of files) {
  if (words.some((w) => w.test(f))) found.push(f)
  let text
  try { text = readFileSync(`${root}/${f}`) } catch { continue } // a file deleted but not yet staged
  if (text.subarray(0, 8000).includes(0)) continue // not text
  const lines = text.toString('utf8').split('\n')
  lines.forEach((l, i) => { if (words.some((w) => w.test(l))) found.push(`${f}:${i + 1}`) })
}
if (found.length) {
  console.error(`Another product is named in ${found.length} place(s); say what it does instead (scripts/no-product-names.mjs):`)
  for (const f of found.slice(0, 200)) console.error('  ' + f)
  process.exit(1)
}
console.log(`No other product is named in ${files.length} files.`)
