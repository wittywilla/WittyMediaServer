// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { Fragment, type ReactNode } from 'react'

/**
 * A translated sentence with links, names or other elements in it: each {name} in the text is replaced by
 * parts[name], so the translator gets one whole sentence and puts the {name} where the language wants it.
 * When the element has words of its own, get both texts with tg(), so they're never in two languages.
 */
export const linked = (text: string, parts: Record<string, ReactNode>): ReactNode[] => text.split(/(\{\w+\})/).map((part, i) => {
  const m = /^\{(\w+)\}$/.exec(part)
  return m && parts[m[1]] !== undefined ? <Fragment key={i}>{parts[m[1]]}</Fragment> : part
})
