// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What came with an album: its booklet and its text files.
import { useEffect, useState } from 'react'
import { t } from '../../i18n'
import { IconClose } from '../../icons'
import { Button, IconButton } from '../../ui/Button'
import { getSongExtra, getSongExtraPath, listSongExtras, type MusicExtra } from '../api/client.generated'
import { BASE, type Http } from '../api/http'
import { Spinner } from '../ui/parts'
import { why } from '../words'

export function ReadPanel({ http, songId, close }: { http: Http; songId: string; close: () => void }) {
  const [files, setFiles] = useState<MusicExtra[] | null>(null)
  const [text, setText] = useState<{ name: string; text: string } | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  useEffect(() => { listSongExtras(http, songId).then((l) => setFiles(l.files), setFailed) }, [http, songId])
  const read = async (name: string) => {
    try {
      const answer = await getSongExtra(http, songId, { name })
      const raw = await answer.text()
      // The server may send the words alone or wrapped.
      const words = answer.headers.get('Content-Type')?.includes('json') ? (JSON.parse(raw) as { text?: string }).text ?? '' : raw
      setText({ name, text: words })
    } catch (e) { setFailed(e) }
  }
  return (
    <section className="mu-panel" aria-label={t('Booklet and extras')}>
      <header className="mu-panel-head">
        <h2>{text ? <bdi>{text.name}</bdi> : t('Booklet and extras')}</h2>
        <IconButton label={t('Hide the booklet and extras')} hideTip onClick={close}><IconClose /></IconButton>
      </header>
      {!!failed && <p className="error" role="alert">{why(failed)}</p>}
      {text ? <>
        <Button size="sm" onClick={() => setText(null)}>{t('Back')}</Button>
        <pre className="mu-big-plain" tabIndex={0} dir="auto">{text.text}</pre>
      </> : !files ? (!failed && <Spinner />) : !files.length ? <p className="mu-none" role="status">{t('Nothing came with this album.')}</p> : (
        <ul className="mu-lists">
          {files.map((f) => <li key={f.name}>{f.kind === 'booklet'
            ? <a className="btn ghost" href={BASE + getSongExtraPath(songId, { name: f.name })} target="_blank" rel="noreferrer">{t('Booklet')}: <bdi>{f.name}</bdi></a>
            : <Button variant="ghost" onClick={() => void read(f.name)}><bdi>{f.name}</bdi></Button>}</li>)}
        </ul>
      )}
    </section>
  )
}
