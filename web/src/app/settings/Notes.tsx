// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useMemo } from 'react'
import { GuideBody } from '../../help/GuideBody'
import { parse } from '../../help/markdown'

/** One version's notes, drawn by the help pages' Markdown reader: nothing in them can act as HTML. */
export default function Notes({ version, text }: { version: string; text: string }) {
  const blocks = useMemo(() => parse(text), [text])
  return <div className="help-prose app-upd-notes"><GuideBody blocks={blocks} signedIn idPrefix={`v${version.replace(/\W/g, '-')}-`} shift={1} /></div>
}
