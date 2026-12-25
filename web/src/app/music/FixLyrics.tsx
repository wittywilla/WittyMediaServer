// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Correcting a song's words for everyone (administrators): another version from online, the text itself, no words at
// all, or forgetting every correction. Timing them is its own editor (LyricTiming.tsx).
import { useState, type FormEvent } from 'react'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input, Textarea } from '../../ui/Field'
import { ask, Dialog } from '../../ui/Overlay'
import { forgetLyrics, saveLyrics, searchLyrics, type Lyrics, type LyricsChoice, type LyricsResult } from '../api/client.generated'
import type { Http } from '../api/http'
import { clock } from '../player/media'
import { why } from '../words'
import { lrcOf } from './lrc'

type Way = 'versions' | 'edit'

export function FixLyrics({ http, lyrics, time, saved, close }: { http: Http; lyrics: Lyrics; time: () => void; saved: () => void; close: () => void }) {
  const itemId = lyrics.songId ?? lyrics.itemId
  const [way, setWay] = useState<Way>('versions')
  const [q, setQ] = useState('')
  const [results, setResults] = useState<LyricsResult[] | null>(null)
  const [text, setText] = useState(() => (lyrics.synced ? lrcOf(lyrics.lines) : lyrics.plain))
  const [busy, setBusy] = useState(false)
  const [failed, setFailed] = useState<unknown>(null)

  const run = async (work: () => Promise<void>) => {
    setBusy(true); setFailed(null)
    try { await work() } catch (e) { setFailed(e) }
    setBusy(false)
  }
  const keep = (choice: LyricsChoice) => run(async () => { await saveLyrics(http, itemId, choice); saved(); close() })
  const search = (e: FormEvent) => { e.preventDefault(); void run(async () => setResults((await searchLyrics(http, itemId, q.trim() ? { q: q.trim() } : {})).results)) }
  const startOver = async () => {
    if (!await ask({ title: t('Start over?'), body: t('The correction, what was found online and the learned timing are forgotten for everyone.'), confirm: t('Start over'), danger: true })) return
    await run(async () => { await forgetLyrics(http, itemId); saved(); close() })
  }
  return (
    <Dialog title={t('Fix lyrics')} onClose={close} size="wide">
      <div className="mu-row" role="group" aria-label={t('How to fix them')}>
        <Button size="sm" aria-pressed={way === 'versions'} onClick={() => setWay('versions')}>{t('Other versions')}</Button>
        <Button size="sm" aria-pressed={way === 'edit'} onClick={() => setWay('edit')}>{t('Edit the words')}</Button>
        <Button size="sm" onClick={time}>{t('Time the lyrics')}</Button>
      </div>
      {!!failed && <p className="error" role="alert">{why(failed)}</p>}
      {way === 'versions' && <>
        <form className="mu-new" onSubmit={search}>
          <Field label={t('Words to search for')} hint={t('Left empty, the song’s title and artist.')}><Input value={q} maxLength={300} onChange={(e) => setQ(e.target.value)} /></Field>
          <Button type="submit" busy={busy}>{t('Search')}</Button>
        </form>
        {results && (results.length ? <ul className="mu-lists">
          {results.map((r) => <li key={r.provider + r.id}><Button variant="ghost" disabled={busy} onClick={() => void keep({ provider: r.provider, id: r.id })}>
            <bdi>{r.title}</bdi> · <bdi>{r.artist}</bdi>{r.durationMs ? ' · ' + clock(r.durationMs / 1000) : ''}{r.synced ? ' · ' + t('With times') : ''}
          </Button></li>)}
        </ul> : <p role="status">{t('Nothing was found.')}</p>)}
      </>}
      {way === 'edit' && <>
        <Field label={t('Words')} hint={t('A time such as [01:02.50] before a line makes it follow the song.')}><Textarea rows={12} dir="auto" value={text} onChange={(e) => setText(e.target.value)} /></Field>
        <Button variant="primary" busy={busy} disabled={!text.trim()} onClick={() => void keep({ text })}>{t('Save')}</Button>
      </>}
      <div className="mu-row">
        <Button size="sm" variant="ghost" disabled={busy} onClick={() => void keep({ instrumental: true })}>{t('This song has no words')}</Button>
        <Button size="sm" variant="ghost" disabled={busy} onClick={() => void startOver()}>{t('Start over')}</Button>
      </div>
    </Dialog>
  )
}
