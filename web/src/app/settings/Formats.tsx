// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState } from 'react'
import { list as listed, t, tk, tn, tx } from '../../i18n'
import { Input } from '../../ui/Field'
import { getMediaTypes, type MediaFormat } from '../api/client.generated'
import { useReload } from '../forms'
import { useSession } from '../session'
import { LinkButton } from '../../ui/Button'
import { LoadFailed, PageHead, Section, Spinner } from '../ui/parts'
import { why } from '../words'
import './lists.css'
import { useTvMode } from '../../tvmode/mode'

// Every file type the server knows, and what happens with it, all from the server's own list with what FFmpeg on that
// computer says added: this page can't say anything the server doesn't do.

const GROUPS: [string, string][] = [
  ['video', tk('Video')], ['audio', tk('Music and audio')], ['subtitle', tk('Subtitles')], ['photo', tk('Photos')],
  ['book', tk('Books')], ['comic', tk('Comics')], ['disc', tk('Discs')], ['playlist', tk('Playlists')], ['sidecar', tk('Files beside your media')],
]
const CODECS: [string, string][] = [['video', tk('Video')], ['audio', tk('Audio')], ['subtitle', tk('Subtitle tracks')]]

const matches = (f: MediaFormat, q: string) => !q || f.name.toLowerCase().includes(q) || f.extensions.some((e) => e.includes(q))

export function Formats() {
  const { http } = useSession()
  const types = useReload(() => getMediaTypes(http))
  const [find, setFind] = useState('')
  const q = find.trim().toLowerCase()
  // A remote moves from one stop to the next, so on a TV each row is one: the list can be read to its end.
  const stop = useTvMode() ? 0 : undefined
  const head = <PageHead title={t('Supported formats')} desc={t('A file’s content decides what it is, not its name. The server plays a file directly whenever your player can, rewraps it when only the wrapper is the trouble, converts the sound alone when only that is, and converts the picture only when nothing simpler would play.')}
    actions={<LinkButton size="sm" to="/help/supported-formats">{t('What each media type supports')}</LinkButton>} />
  if (!types.value) return <>{head}{types.failed ? <LoadFailed what={t('The list of formats')} why={why(types.failed)} retry={types.reload} /> : <Spinner />}</>
  const { formats, codecs, ffmpeg } = types.value
  const missing = formats.filter((f) => !f.available)
  const groups = GROUPS.map(([id, title]) => ({ id, title, rows: formats.filter((f) => f.category === id && matches(f, q)) })).filter((g) => g.rows.length)
  return (
    <>
      {head}
      {missing.length > 0 && (
        <p className="formats-missing" tabIndex={stop}>
          {tn('This server’s FFmpeg can’t handle this one: {names}.', 'This server’s FFmpeg can’t handle these {count}: {names}.', missing.length, { names: listed(missing.map((f) => f.name)) })}
          {' '}{t('They’re listed below, marked “needs more”, and their files stay in your library.')}
        </p>
      )}
      <Input className="lists-find" type="search" aria-label={t('Find a format or extension')} placeholder={t('Find a format or extension')} value={find} onChange={(e) => setFind(e.target.value)} />
      <p className="muted" role="status">{groups.length ? '' : t('Nothing here matches “{query}”. A file of a kind this server doesn’t list may still be recognized by its content.', { query: find })}</p>
      {groups.map((g) => (
        <Section key={g.id} title={tx(g.title)}>
          <div className="formats-table" role="table" aria-label={tx(g.title)}>
            <div className="formats-row formats-title" role="row">
              <span role="columnheader">{t('Format')}</span><span role="columnheader">{t('Extensions')}</span><span role="columnheader">{t('How it plays')}</span><span role="columnheader">{t('Needs')}</span>
            </div>
            {g.rows.map((f) => (
              <div className="formats-row" role="row" key={f.id} tabIndex={stop}>
                <span role="cell"><b dir="auto">{f.name}</b>{f.notes && <small className="muted">{tx(f.notes)}</small>}</span>
                <span role="cell" className="formats-exts">{f.folder ? t('A folder') : <bdi dir="ltr">{f.extensions.join(' ')}</bdi>}</span>
                <span role="cell">{tx(f.playsText)}</span>
                <span role="cell">{f.available ? tx(f.needs) : <b className="formats-needs">{t('Needs more: {what}', { what: tx(f.needs) })}</b>}</span>
              </div>
            ))}
          </div>
        </Section>
      ))}
      <Section title={t('Codecs the server knows by name')}>
        {CODECS.map(([kind, label]) => <p key={kind} tabIndex={stop}><b>{tx(label)}: </b>{listed([...new Set(codecs.filter((c) => c.kind === kind).map((c) => c.name))])}</p>)}
        {ffmpeg !== undefined && <p className="muted formats-ffmpeg"><bdi>{ffmpeg || t('FFmpeg wasn’t found.')}</bdi></p>}
      </Section>
    </>
  )
}
