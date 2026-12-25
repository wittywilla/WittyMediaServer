// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The "File" part of the title's editor: what the .wittyinfo (a song's: .wittyaudio) holds in plain words, taking a
// copy, and taking one in after seeing what it would change.

import { useRef, useState, type ChangeEvent } from 'react'
import { num, t } from '../../i18n'
import { useSession } from '../session'
import { Button } from '../../ui/Button'
import { Notice } from '../../ui/Notice'
import { ask } from '../../ui/Overlay'
import { deleteWittyinfo, exportWittyinfoPath, getWittyinfo, importWittyinfo, useWittyinfoAnyway as forceWittyinfo } from '../api/client.generated'
import type { WittyInfo } from '../api/client.generated'
import { BASE } from '../api/http'
import { saveFile } from '../screens/files'
import { useReload } from '../forms'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'
import { changes, summary, type Part } from './fileSummary'
import { keptWords } from './keptWords'

const names: Record<Part, () => string> = {
  details: () => t('Details of the title'), pictures: () => t('Pictures'), skips: () => t('Parts to skip'), scenes: () => t('Scenes'),
  content: () => t('Content marks'), subtitles: () => t('Subtitles'), languages: () => t('Languages'), lyrics: () => t('Lyrics'),
  people: () => t('People'), extras: () => t('Extras and clips'), notes: () => t('Notes and commentary'), other: () => t('Other information'),
}

const Damage = ({ problems }: { problems: NonNullable<WittyInfo['problems']> }) => (
  <details className="tf-damage">
    <summary>{t('Details')}</summary>
    <ul className="tf-problems">{problems.map((p, i) => <li key={i}><bdi>{p.where}</bdi>: {p.what}</li>)}</ul>
  </details>
)

export function FilePart({ target, id }: { target: 'item' | 'show'; id: string }) {
  const { http } = useSession()
  const file = useReload(() => getWittyinfo(http, target, id))
  const [incoming, setIncoming] = useState<{ name: string; bytes: Uint8Array; holds: WittyInfo } | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<unknown>(null)
  const [notice, setNotice] = useState('')
  const picker = useRef<HTMLInputElement>(null)

  const run = async (what: () => Promise<void>) => {
    setBusy(true); setError(null); setNotice('')
    try { await what(); file.reload() } catch (e) { setError(e) }
    setBusy(false)
  }
  const picked = (e: ChangeEvent<HTMLInputElement>) => {
    const chosen = e.target.files?.[0]
    e.target.value = ''
    if (!chosen) return
    void run(async () => {
      const bytes = new Uint8Array(await chosen.arrayBuffer())
      setIncoming({ name: chosen.name, bytes, holds: await importWittyinfo(http, target, id, bytes, 'application/octet-stream', { preview: true }) })
    })
  }
  const takeIn = () => run(async () => {
    if (!incoming) return
    const answer = await importWittyinfo(http, target, id, incoming.bytes, 'application/octet-stream')
    setIncoming(null)
    setNotice(keptWords(answer.keptBecause, 'video') ?? t('Imported.'))
  })
  const forget = async () => {
    if (!await ask({ title: t('Remove this file?'), body: t('What it holds stops being used. A file beside the video is kept with .bak on the end of its name.'), confirm: t('Remove'), cancel: t('Keep it'), danger: true })) return
    await run(async () => { await deleteWittyinfo(http, target, id, { file: true }) })
  }

  const now = file.value
  if (!now) return file.failed ? <LoadFailed what={t('File')} why={why(file.failed)} retry={file.reload} /> : <Spinner />
  const has = summary(now.info as Record<string, unknown> | undefined)
  const shown = incoming ? changes(now.info as Record<string, unknown> | undefined, incoming.holds.info as Record<string, unknown> | undefined) : []
  return (
    <div className="te-stack">
      {!!error && <p className="error" role="alert">{why(error)}</p>}
      {notice && <Notice tone="ok">{notice}</Notice>}
      <p>{now.origin === 'file' ? t('Beside the media: {path}', { path: now.path ?? '' }) : now.origin ? t('Kept by the server, not beside the media.') : t('This title has no file of its own yet. Saving anything here makes one.')}</p>
      {now.fileError && <Notice tone="warn">{t('The file beside the media can’t be read, so it is not used: {why}', { why: now.fileError })}</Notice>}
      {now.newer && <Notice tone="info">{t('This file was made by a newer version. What this server doesn’t know of it is kept as it is.')}</Notice>}
      {now.match && !now.match.usable && <Notice tone="warn" action={<Button size="sm" disabled={busy} onClick={() => void run(async () => { await forceWittyinfo(http, target, id, { use: true }) })}>{t('Use it anyway')}</Button>}>{t('This file was made for another copy of the video.')}</Notice>}
      {!!now.problems?.length && <Notice tone="warn">{t('Parts of this file are damaged, so they aren’t used.')}<Damage problems={now.problems} /></Notice>}
      {!incoming && has.length > 0 && <ul className="tf-holds">{has.map((c) => <li key={c.key}><span>{names[c.key]()}</span><b>{num(c.n)}</b></li>)}</ul>}
      {incoming && (
        <section className="te-section" aria-label={t('What importing it would change')}>
          <h3>{t('What importing {name} would change', { name: incoming.name })}</h3>
          <ul className="tf-holds">{shown.map((c) => <li key={c.key}><span>{names[c.key]()}</span><span>{c.changed ? t('{before} now, {after} after', { before: num(c.before), after: num(c.after) }) : t('No change')}</span></li>)}</ul>
          {!!incoming.holds.problems?.length && <Notice tone="warn">{t('Parts of this file are damaged, so it can’t be imported.')}<Damage problems={incoming.holds.problems} /></Notice>}
          <div className="te-row">
            <Button variant="primary" busy={busy} disabled={!!incoming.holds.problems?.length} onClick={() => void takeIn()}>{t('Import')}</Button>
            <Button variant="ghost" onClick={() => setIncoming(null)}>{t('Cancel')}</Button>
          </div>
        </section>
      )}
      {!incoming && <div className="te-row">
        <Button disabled={!now.info} onClick={() => saveFile(BASE + exportWittyinfoPath(target, id))}>{t('Download a copy')}</Button>
        <Button busy={busy} onClick={() => picker.current?.click()}>{t('Import a file…')}</Button>
        <Button variant="danger" className="tf-remove" disabled={busy || !now.info} onClick={() => void forget()}>{t('Remove this file')}</Button>
      </div>}
      <input ref={picker} type="file" accept=".wittyinfo,.wittyaudio,.json" hidden onChange={picked} />
    </div>
  )
}
