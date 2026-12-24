// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Writes what still needs translating, and how complete each language is. Run from web/:
//   node scripts/i18n-missing.mjs [out-folder] [--batch N] [language …]
//   out-folder   gets <language>.json, {"English": ""} for each missing or changed text; with --batch N, files of N
//                texts each: <language>.001.json, <language>.002.json, …
// src/i18n/completeness.json (percent per language, read by the language pickers) is written on every run.
import { mkdir, readdir, rm, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { catalogues, i18n, missingIn, sourceKeys } from './i18n-sources.mjs'

const args = process.argv.slice(2)
const at = args.indexOf('--batch')
const batch = at < 0 ? 0 : Number(args.splice(at, 2)[1])
if (at >= 0 && !(Number.isInteger(batch) && batch > 0)) throw new Error('--batch takes a whole number above 0')
const [out, ...only] = args

const [keys, all] = await Promise.all([sourceKeys(), catalogues()])
const complete = {}
if (out) await mkdir(out, { recursive: true })
const before = out ? await readdir(out) : []
for (const [lang, cat] of all) {
  const missing = missingIn(cat, keys)
  complete[lang] = Math.floor((100 * (keys.length - missing.length)) / keys.length)
  if (!out || (only.length && !only.includes(lang))) continue
  console.log(`${lang}: ${missing.length} missing or changed, ${complete[lang]}% translated`)
  // An earlier run's files for this language would be translated twice.
  const mine = new RegExp(`^${lang}(\\.\\d{3,})?\\.json$`)
  await Promise.all(before.filter((f) => mine.test(f)).map((f) => rm(join(out, f))))
  const size = batch || missing.length
  for (let i = 0; i < missing.length; i += size) {
    const name = batch ? `${lang}.${String(i / size + 1).padStart(3, '0')}.json` : `${lang}.json`
    await writeFile(join(out, name), JSON.stringify(Object.fromEntries(missing.slice(i, i + size).map((k) => [k, ''])), null, 2) + '\n')
  }
}
await writeFile(join(i18n, 'completeness.json'), JSON.stringify(complete, null, 2) + '\n')
console.log(`${keys.length} messages; completeness written`)
