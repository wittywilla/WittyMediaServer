// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// /read/:item: a book or a comic, over the whole window. The server says what the book has (getReader): chapters are read
// as text, pages as pictures, and a PDF from its file.

import { useCallback, useEffect, useState } from 'react'
import { useParams } from 'react-router-dom'
import { t } from '../../i18n'
import { LinkButton, Button } from '../../ui/Button'
import { getItem, getReader, signViewAddress, type Item, type Reading } from '../api/client.generated'
import { Failed } from '../api/http'
import { useMe, useSession } from '../session'
import { useTitle } from '../ui/a11y'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'
import { loadViews } from '../views/catalog'
import { readerTarget, wholeAddress } from '../views/bridge'
import { PageBook } from './PageBook'
import { Shell, useLeave, useReadingKeys } from './shell'
import { TextBook } from './TextBook'

type Opened = { item: Item; reading: Reading; pdfUrl?: string } | { item: Item; none: true }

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
      if (reading.format !== 'pdf') return reading.spine?.length || reading.pages ? { item, reading } : { item, none: true as const }
      // A PDF's file has an address only through the reading module's view.
      const target = readerTarget(await loadViews(http), reading.module, reading.format)
      if (!target) return { item, none: true as const }
      const signed = await signViewAddress(http, target.module, target.view, { kind: 'file', item: id })
      return { item, reading, pdfUrl: wholeAddress(signed.url, window.location.href, false) }
    })().then((o) => { if (!gone) setOpened(o) }, (e) => { if (!gone) setFailed(e) })
    return () => { gone = true }
  }, [http, id])
  useEffect(load, [load])
  useTitle(opened?.item.title ?? t('Reading'))

  if (failed || !opened) return <Waiting leave={leave} failed={failed} retry={load} />
  if ('none' in opened) return <NoReader item={opened.item} leave={leave} />
  const { item, reading, pdfUrl } = opened
  const start = item.progress && !item.progress.watched ? item.progress.positionMs / 1000 : 0
  if (!pdfUrl && reading.spine?.length) return <TextBook item={id} reading={reading} start={start} />
  return <PageBook item={id} reading={reading} start={start} pdfUrl={pdfUrl} />
}

function Waiting({ leave, failed, retry }: { leave: () => void; failed: unknown; retry: () => void }) {
  useReadingKeys({ next: () => {}, previous: () => {}, first: () => {}, last: () => {}, leave }, false, true)
  return (
    <Shell title={t('Reading')} leave={leave}>
      {failed ? <LoadFailed what={t('This book')} why={why(failed)} retry={retry} /> : <Spinner />}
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
