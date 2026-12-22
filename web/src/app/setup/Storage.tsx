// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState } from 'react'
import { t } from '../../i18n'
import { fileSizeText } from '../../sizeText'
import { Button } from '../../ui/Button'
import { Field, Input } from '../../ui/Field'
import { getDataLocation, getDataMoveProgress, moveData, type DataChoice } from '../api/client.generated'
import { useReload } from '../forms'
import { useWhile } from '../restart'
import { useSession } from '../session'
import { Bar, LoadFailed, Row, Section, Spinner } from '../ui/parts'
import { why } from '../words'
import type { StepProps } from './more'

/** Where the server keeps its data. Choosing another folder restarts the server, which copies it and checks the copy. */
export function StorageStep({ head, actions }: StepProps) {
  const { http } = useSession()
  const location = useReload(() => getDataLocation(http))
  const [moving, setMoving] = useState<{ done?: number; total?: number } | null>(null)
  const [path, setPath] = useState('')
  const [failure, setFailure] = useState('')
  const [said, setSaid] = useState('')
  const [busy, setBusy] = useState(false)

  useWhile(!!moving, 1000, () => {
    getDataMoveProgress(http).then((p) => {
      if (p.moving) { setMoving(p); return }
      setMoving(null)
      if (p.last && !p.last.ok) setFailure(p.last.error ?? t('The data couldn’t be moved. It is where it was.'))
      else setSaid(t('Your data is in the chosen folder.'))
      location.reload()
    }, () => { /* the server is away while it starts again */ })
  })
  const choose = async (choice: DataChoice) => {
    setBusy(true)
    setFailure('')
    setSaid('')
    try {
      const move = await moveData(http, choice)
      if (move.restarting) setMoving({})
      else { setSaid(t('Your data stays where it is.')); location.reload() }
    } catch (e) { setFailure(why(e)) }
    setBusy(false)
  }
  const v = location.value
  return (
    <section className="su-narrow">
      {head}
      {moving ? (
        <div role="status"><p>{t('Moving…')}</p><Bar value={moving.total ? ((moving.done ?? 0) / moving.total) * 100 : undefined} label={t('How much is copied')} /></div>
      ) : !v ? (location.failed ? <LoadFailed what={t('Data folder')} why={why(location.failed)} retry={location.reload} /> : <Spinner />) : (
        <>
          <Section>
            {v.options.filter((o) => o.choice !== 'custom').map((o) => (
              <Row key={o.choice} label={o.current ? t('Keep it here') : o.choice === 'documents' ? t('In your Documents folder') : t('With the program')}
                desc={<><bdi>{o.path}</bdi>{o.freeBytes !== undefined && <><br />{t('{size} free', { size: fileSizeText(o.freeBytes) })}</>}{o.syncedBy && <><br />{t('{name} syncs this folder, which can damage the data.', { name: o.syncedBy })}</>}{o.why && <><br />{o.why}</>}</>}>
                <Button size="sm" variant={o.current ? 'primary' : undefined} disabled={busy || !o.available} aria-label={t('Use {path}', { path: o.path })} onClick={() => void choose({ choice: o.choice })}>{t('Use this')}</Button>
              </Row>
            ))}
          </Section>
          {v.movable ? (
            <form onSubmit={(e) => { e.preventDefault(); if (path.trim()) void choose({ choice: 'custom', path: path.trim() }) }}>
              <Field label={t('Another folder')} hint={t('The whole path, on the server’s computer.')}><Input value={path} onChange={(e) => setPath(e.target.value)} maxLength={4096} spellCheck={false} /></Field>
              <Button type="submit" disabled={busy || !path.trim()}>{t('Move it there')}</Button>
            </form>
          ) : <p className="muted">{v.why ?? t('It can’t be moved from here.')}</p>}
        </>
      )}
      {said && <p role="status">{said}</p>}
      {failure && <div className="error" role="alert">{failure}</div>}
      {!moving && actions}
    </section>
  )
}
