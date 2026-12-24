// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Lists the messages that a language has no translation for, and translations whose {names} don't match the English.
// Run from web/:  node scripts/i18n-check.mjs [language] [--keys]
//   --keys   prints every message, one per line (for writing a catalogue)
// To write them out for translating: scripts/i18n-missing.mjs.
import { catalogues, missingIn, sourceKeys } from './i18n-sources.mjs'

const args = process.argv.slice(2)
const keys = await sourceKeys()
if (args.includes('--keys')) { for (const k of keys) console.log(k); process.exit(0) }
const only = args.find((a) => !a.startsWith('-'))
for (const [lang, cat] of await catalogues(only ? [only] : [])) {
  const missing = missingIn(cat, keys)
  console.log(`${lang}: ${keys.length - missing.length} of ${keys.length} translated`)
  if (only) for (const k of missing) console.log('  missing:', k)
}
console.log(`${keys.length} messages`)
