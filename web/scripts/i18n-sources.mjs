// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Reads the app's English messages and the catalogues, all files at once: one after another is minutes on a disk that
// answers slowly (a disk image), because each file waits its turn.
process.env.UV_THREADPOOL_SIZE ||= '64'
const { readdir, readFile } = await import('node:fs/promises')
const { join } = await import('node:path')
const { fileURLToPath } = await import('node:url')
const { keysIn } = await import('../src/i18n/extract.ts')
const { placeholders } = await import('../src/i18n/core.ts')

export const i18n = fileURLToPath(new URL('../src/i18n/', import.meta.url))
const src = fileURLToPath(new URL('../src/', import.meta.url))
const json = async (p) => JSON.parse(await readFile(p, 'utf8'))

async function walk(dir) {
  const all = await readdir(dir, { withFileTypes: true })
  return (await Promise.all(all.map((f) => (f.isDirectory() ? walk(join(dir, f.name)) : /\.(tsx?|mts)$/.test(f.name) ? [join(dir, f.name)] : [])))).flat()
}

/** Every catalogue key the app can ask for: its own messages and the server's. */
export async function sourceKeys() {
  const files = await walk(src)
  const [texts, server, plurals] = await Promise.all([Promise.all(files.map((f) => readFile(f, 'utf8'))), json(join(i18n, 'server-keys.json')), json(join(i18n, 'server-plurals.json'))])
  return [...new Set([...texts.flatMap(keysIn), ...server, ...Object.values(plurals)])].sort()
}

/** Each language (or only those named) with its merged catalogue. */
export async function catalogues(only = []) {
  const dir = join(i18n, 'locales')
  const langs = (await readdir(dir)).filter((l) => !only.length || only.includes(l)).sort()
  return Promise.all(langs.map(async (lang) => {
    const files = (await readdir(join(dir, lang))).sort()
    return [lang, Object.assign({}, ...(await Promise.all(files.map((f) => json(join(dir, lang, f))))))]
  }))
}

// A translation is out of date when it uses other {names} than the English ({count} may be left out of a form).
const names = (text) => placeholders(text).filter((p) => p !== 'count').join()
const fits = (key, message) => {
  const forms = (typeof message === 'string' ? [message] : Object.values(message ?? {})).filter(Boolean)
  return forms.length > 0 && forms.every((f) => names(f) === names(key))
}

/** The keys a catalogue has nothing for, or something that no longer fits. "context|English" may use the plain English. */
export function missingIn(cat, keys) {
  return keys.filter((k) => {
    const cut = k.indexOf('|')
    if (Object.hasOwn(cat, k)) return !fits(cut > 0 ? k.slice(cut + 1) : k, cat[k])
    const plain = cut > 0 ? k.slice(cut + 1) : ''
    return !(plain && Object.hasOwn(cat, plain) && fits(plain, cat[plain]))
  })
}
