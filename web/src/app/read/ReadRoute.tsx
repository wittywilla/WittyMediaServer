// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// /read/:item: a book or a comic. The reading module's view opens it; where the module has no view, the app reads what
// the server says the book has (getReader): chapters as text, or pages as pictures.

import { useCallback, useEffect, useState } from 'react'
import { Navigate, useParams } from 'react-router-dom'
import { t } from '../../i18n'
import { LinkButton, Button } from '../../ui/Button'
import { getItem, getReader, type Item, type Reading } from '../api/client.generated'
import { Failed } from '../api/http'
import { useMe, useSession } from '../session'
import { useTitle } from '../ui/a11y'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'
import { readerParams, readerTarget, viewPath } from '../views/bridge'
import { loadViews } from '../views/catalog'
import { PageBook } from './PageBook'
import { refusalOf, RefusalWords } from './refusal'
import { Shell, useLeave, useReadingKeys } from './shell'
import { TextBook } from './TextBook'

type Opened = { item: Item; reading: Reading } | { item: Item; none: true } | { item: Item; view: string }

export function ReadRoute() {
  const { item: id = '' } = useParams()
  return <Book key={id} id={id} />
}

function Book({ id }: { id: string }) {
  const { http } = useSession()
  const [opened, setOpened] = useState<Opened | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const leave = useLeave(id)
  const load = useCallback(() => {
    let gone = false
    setFailed(null); setOpened(null)
    void (async () => {
      const item = await getItem(http, id)
      let reading: Reading
      try { reading = await getReader(http, id) } catch (e) {
        if (e instanceof Failed && e.status === 404) return { item, none: true as const }
        throw e
      }
      // Reading is the module's: its reader view wherever it has one. The pages below are only for one without a view.
      // It opens at the saved place (hello's start); a finished book opens at the beginning.
      const list = await loadViews(http).catch(() => null)
      const to = readerTarget(list, reading.module, reading.format)
      if (to) return { item, view: viewPath(to.module, to.view, readerParams(item.progress?.watched ? { ...item, progress: undefined } : item, reading)) }
      // A PDF is drawn by its module's view alone.
      if (reading.format === 'pdf' || !(reading.spine?.length || reading.pages)) return { item, none: true as const }
      return { item, reading }
    })().then((o) => { if (!gone) setOpened(o) }, (e) => { if (!gone) setFailed(e) })
    return () => { gone = true }
  }, [http, id])
  useEffect(load, [load])
  useTitle(opened?.item.title ?? t('Reading'))

  if (failed || !opened) return <Waiting leave={leave} failed={failed} retry={load} />
  if ('none' in opened) return <NoReader item={opened.item} leave={leave} />
  if ('view' in opened) return <Navigate replace to={opened.view} />
  const { item, reading } = opened
  const start = item.progress && !item.progress.watched ? item.progress.positionMs / 1000 : 0
  if (reading.spine?.length) return <TextBook item={id} reading={reading} start={start} />
  return <PageBook item={id} reading={reading} start={start} />
}

function Waiting({ leave, failed, retry }: { leave: () => void; failed: unknown; retry: () => void }) {
  useReadingKeys({ next: () => {}, previous: () => {}, first: () => {}, last: () => {}, leave }, false, true)
  const refused = refusalOf(failed)
  return (
    <Shell title={t('Reading')} leave={leave}>
      {refused ? (
        <div className="rd-over" role="alert">
          <RefusalWords of={refused} />
          <Button onClick={retry}>{t('Try again')}</Button>
          <Button variant="ghost" onClick={leave}>{t('Back')}</Button>
        </div>
      ) : failed ? <LoadFailed what={t('This book')} why={why(failed)} retry={retry} /> : <Spinner />}
    </Shell>
  )
}

function NoReader({ item, leave }: { item: Item; leave: () => void }) {
  const admin = useMe().role === 'admin'
  useReadingKeys({ next: () => {}, previous: () => {}, first: () => {}, last: () => {}, leave }, false, true)
  return (
    <Shell title={item.title} leave={leave}>
      <div className="rd-over" role="status">
        <h2>{t('No reader for this format')}</h2>
        <p>{item.kind === 'comic' ? t('Comics are read by the WittyComics module.') : t('Books are read by the WittyEbook module (EPUB) or the WittyPDF module (PDF).')}</p>
        <p className="muted">{admin ? t('Add it, or turn it on, under Modules.') : t('Ask whoever runs this server to add it.')}</p>
        {admin ? <LinkButton to="/settings/modules">{t('Open Modules')}</LinkButton> : <Button onClick={leave}>{t('Back')}</Button>}
      </div>
    </Shell>
  )
}
