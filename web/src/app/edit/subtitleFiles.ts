// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A subtitle file picked to be added: whether it can be, what its name says of it, and the name it is kept under. Pure.

export const MAX_BYTES = 4 * 1024 * 1024
export const ENDINGS = ['.srt', '.vtt', '.ass', '.ssa']

export type Refusal = 'type' | 'big' | 'empty' | 'encoding' | 'notSubtitles'

const endingOf = (name: string) => ENDINGS.find((e) => name.toLowerCase().endsWith(e))

/** Why a file can't be added, by its name and size alone; null when it may be read. */
export function refusedFile(name: string, size: number): Refusal | null {
  if (!endingOf(name)) return 'type'
  if (size > MAX_BYTES) return 'big'
  return size === 0 ? 'empty' : null
}

/** The file's words, or why it is refused. */
export function readText(name: string, bytes: Uint8Array): { text: string } | { refused: Refusal } {
  const early = refusedFile(name, bytes.length)
  if (early) return { refused: early }
  let text: string
  try { text = new TextDecoder('utf-8', { fatal: true }).decode(bytes) } catch { return { refused: 'encoding' } }
  // UTF-16 without a mark decodes, full of zeros.
  if (text.includes('\0')) return { refused: 'encoding' }
  const ending = endingOf(name)
  const timed = ending === '.ass' || ending === '.ssa' ? /^Dialogue:/m : /\d:\d\d[.,]\d{1,3}\s*-->/
  return timed.test(text) ? { text } : { refused: 'notSubtitles' }
}

// The ways a file name writes a language, to the two-letter code.
const CODES: Record<string, string> = {}
for (const [code, ...names] of [
  ['en', 'eng', 'english'], ['es', 'spa', 'spanish'], ['fr', 'fre', 'fra', 'french'], ['de', 'ger', 'deu', 'german'],
  ['it', 'ita', 'italian'], ['pt', 'por', 'portuguese'], ['nl', 'dut', 'nld', 'dutch'], ['sv', 'swe', 'swedish'],
  ['da', 'dan', 'danish'], ['no', 'nor', 'nob', 'norwegian'], ['fi', 'fin', 'finnish'], ['pl', 'pol', 'polish'],
  ['cs', 'cze', 'ces', 'czech'], ['hu', 'hun', 'hungarian'], ['el', 'gre', 'ell', 'greek'], ['tr', 'tur', 'turkish'],
  ['ru', 'rus', 'russian'], ['uk', 'ukr', 'ukrainian'], ['ja', 'jpn', 'japanese'], ['ko', 'kor', 'korean'],
  ['zh', 'chi', 'zho', 'chinese'], ['hi', 'hin', 'hindi'], ['ar', 'ara', 'arabic'], ['he', 'heb', 'hebrew'],
  ['th', 'tha', 'thai'], ['vi', 'vie', 'vietnamese'],
]) for (const n of [code, ...names]) CODES[n] = code

/** The last words of a name, where a language and a kind are written: "film.en.forced.srt". Never its first. */
function tags(name: string): string[] {
  const ending = endingOf(name)
  return name.slice(0, name.length - (ending?.length ?? 0)).split(/[\s._()[\]]+/).filter(Boolean).slice(1).slice(-3)
}

/** The language a file's name gives, as a code; '' when it gives none. */
export function guessLanguage(name: string): string {
  const found = tags(name).reverse()
  for (const [n, tag] of found.entries()) {
    const [lang, region, ...more] = tag.split('-')
    const code = CODES[lang.toLowerCase()]
    // "en.hi" is English for the hard of hearing, not Hindi.
    if (tag.toLowerCase() === 'hi' && found.slice(n + 1).some((x) => CODES[x.toLowerCase()])) continue
    if (code && !more.length && (!region || /^[a-z]{2}$/i.test(region))) return region ? `${code}-${region.toUpperCase()}` : code
  }
  return ''
}

export type Kind = 'full' | 'forced' | 'sdh'

export function guessKind(name: string): Kind {
  const found = tags(name).map((x) => x.toLowerCase())
  if (found.includes('forced')) return 'forced'
  if (found.includes('sdh') || found.includes('cc')) return 'sdh'
  return found.some((x, n) => x === 'hi' && found.slice(0, n).some((y) => CODES[y])) ? 'sdh' : 'full'
}

/** The name the file is kept under: plain letters, digits, dots and dashes, and none that is already taken. */
export function keptName(name: string, taken: string[]): string {
  const ending = endingOf(name) ?? '.srt'
  const stem = name.slice(0, name.length - ending.length).normalize('NFKD').replace(/\p{M}/gu, '')
    .replace(/[^A-Za-z0-9._-]+/g, '-').replace(/^[^A-Za-z0-9]+/, '').slice(0, 70).replace(/[._-]+$/, '') || 'subtitles'
  const used = new Set(taken.map((x) => x.toLowerCase()))
  let out = stem + ending
  for (let n = 2; used.has(out.toLowerCase()); n++) out = `${stem}-${n}${ending}`
  return out
}
