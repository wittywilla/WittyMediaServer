// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { Link } from 'react-router-dom'
import { tg } from '../i18n'
import { linked } from './linked'

/** A whole sentence with {link} in it, and the link's words: give both as tk('…'). Both translated, or both English. */
export function sentenceLink(sentence: string, to: string, label: string) {
  const [text, words] = tg(sentence, label)
  return linked(text, { link: <Link to={to}>{words}</Link> })
}
