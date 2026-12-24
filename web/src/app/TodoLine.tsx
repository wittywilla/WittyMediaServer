// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What an administrator still has to do (the legal notice, a newer server, a module to set up), as one slim line over
// the settings menu. The server keeps the list (the page admin/to-do) and puts the same line on Home itself.
import { useEffect, useState } from 'react'
import { Link } from 'react-router-dom'
import { t } from '../i18n'
import { fetchPage } from '../sdui/client'
import type { Node } from '../sdui/screens'
import { useDevice } from '../sdui/useDevice'
import { useChanges } from './events'

const PAGE = 'admin/to-do'
const count = (n: Node): number => (n.type === 'Notice' ? 1 : (n.children ?? []).reduce((sum, c) => sum + count(c), 0))

export function TodoLine() {
  const device = useDevice()
  const [left, setLeft] = useState(0)
  const [asked, again] = useState(0)
  useEffect(() => {
    const stop = new AbortController()
    fetchPage(PAGE, device, {}, { signal: stop.signal }).then(
      (doc) => setLeft(count(doc.root)),
      () => { if (!stop.signal.aborted) setLeft(0) })
    return () => stop.abort()
  }, [device, asked])
  useChanges(['server'], () => again((n) => n + 1))
  if (!left) return null
  return (
    <div className="ui-notice info todo-line">
      <strong>{t('Things to finish: {n}', { n: left })}</strong>
      <Link className="btn sm" to={'/page/' + encodeURIComponent(PAGE)}>{t('Show')}</Link>
    </div>
  )
}
