// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What a title kept on this device is said to be, in words.
import { bidi, date, num, t } from '../../i18n'
import { fileSizeText } from '../../sizeText'
import { daysLeft, expired, percent, type Kept } from './model.ts'

const share = (n: number) => num(n / 100, { style: 'percent' })

/** Why this browser can't keep anything, for the page that is asked for all the same. */
export const whyNot = (): string => (window.isSecureContext
  ? t('This browser can’t store movies. Use a current version of Chrome, Edge, Firefox or Safari, outside a private window, or one of the WittyMediaServer apps.')
  : t('Browsers only store movies from an address that starts with https. Open this server at its https address, or use one of the WittyMediaServer apps.'))

export const qualityName = (s: { quality: string; label: string }) => (s.quality === 'original' ? t('Original') : s.label)

/** The line under a title: its show and place, or its year, and its size. */
export const aboutKept = (k: Kept): string => [k.show, k.at, k.show ? '' : k.year && String(k.year), qualityName(k), k.state === 'ready' ? fileSizeText(k.bytes) : ''].filter(Boolean).map(bidi).join(' · ')

/** How it goes, or how long it may be watched. */
export function howKept(k: Kept, now: number): string {
  const n = percent(k)
  if (k.stalled) return t('Waiting for your server. It goes on by itself.')
  switch (k.state) {
    case 'waiting': return k.position && k.position > 1 ? t('Number {n} in line on the server', { n: num(k.position) }) : t('Waiting for the server')
    case 'making': return n === undefined ? t('The server is preparing it') : t('The server is preparing it: {percent}', { percent: share(n) })
    case 'getting': return t('Downloading: {got} of {total}', { got: fileSizeText(k.got), total: fileSizeText(k.bytes) })
    case 'paused': return n ? t('Paused at {percent}', { percent: share(n) }) : t('Paused')
    case 'failed': return faultWords(k)
  }
  if (expired(k, now)) return t('Connect to your server once to watch this again.')
  const left = daysLeft(k.endsAt, now)
  return left < 1 ? t('Watch it today, or connect to your server to keep it longer.') : t('Ready to watch until {date}', { date: date(k.endsAt!, { dateStyle: 'medium' }) })
}

function faultWords(k: Kept): string {
  switch (k.fault) {
    case 'full': return t('There isn’t enough room on this device. Remove something, or choose a smaller size.')
    case 'gone': return t('The server no longer has this copy. Try again, or choose another size.')
    case 'made': return t('The server couldn’t prepare this size. Choose another one.')
    case 'unsupported': return t('This browser couldn’t store the movie.')
    case 'said': return k.said || t('Something went wrong')
    default: return t('Something went wrong')
  }
}

/** For the menu: what pressing it is about now. */
export const menuKept = (k: Kept | undefined): string => {
  if (!k) return t('Download')
  if (k.state === 'ready') return t('On this device')
  if (k.state === 'failed') return t('Download failed')
  const n = percent(k)
  return n === undefined || k.state === 'paused' ? t('Downloading') : t('Downloading: {percent}', { percent: share(n) })
}
