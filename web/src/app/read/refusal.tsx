// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A refusal to open a book (a locked PDF): the server's title with its detail under it.

import { tx } from '../../i18n'
import { Failed } from '../api/http'

export type Refusal = { title: string; detail?: string; code?: string }

/** The refusal in a failure; null when the server gave it no heading (no answer, say). */
export const refusalOf = (e: unknown): Refusal | null => (e instanceof Failed && e.title ? { title: e.title, detail: e.detail, code: e.code } : null)

export function RefusalWords({ of }: { of: Refusal }) {
  return <><strong>{tx(of.title)}</strong>{of.detail && <p>{tx(of.detail)}</p>}</>
}
