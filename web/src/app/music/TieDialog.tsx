// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Tying a song to its music video, from either end: what is tied, what the server suggests, and a search. Only those
// the server says may change the ties get the buttons.
import { useCallback, useEffect, useState, type FormEvent } from 'react'
import { Link } from 'react-router-dom'
import { num, t, tk } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input } from '../../ui/Field'
import { ask, Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { getMusicCandidates, getMusicLinks, setSongVideo, tieMusic, untieMusic, type MusicLinks, type MusicLinkSide, type MusicLinkView } from '../api/client.generated'
import type { Http } from '../api/http'
import { clock, playPath } from '../player/media'
import { useMe } from '../session'
import { Spinner } from '../ui/parts'
import { why } from '../words'
import { mayChooseVideo, mayTie } from './linkModel'
import { names } from './names'

export const HOW: Record<string, string> = {
  isrc: tk('Same recording code'), recording: tk('Same recording'), name: tk('Same name'), close: tk('Similar name'), hand: tk('Tied by hand'),
}

export function Side({ s }: { s: MusicLinkSide }) {
  return <span className="mu-words"><bdi className="mu-title">{s.title}</bdi><span className="mu-sub">{names([s.artist, s.album, !!s.runtimeSec && clock(s.runtimeSec)])}</span></span>
}

export function TieDialog({ http, itemId, close }: { http: Http; itemId: string; close: () => void }) {
  const [links, setLinks] = useState<MusicLinks | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const [q, setQ] = useState('')
  const [found, setFound] = useState<MusicLinkSide[] | null>(null)
  const [busy, setBusy] = useState(false)
  const load = useCallback(() => getMusicLinks(http, itemId).then(setLinks, setFailed), [http, itemId])
  useEffect(() => { void load() }, [load])
  const song = links?.role === 'song'
  const may = mayTie(links)
  const me = useMe()
  // From the song's end, an administrator says which video is the song's.
  const chooses = song && mayChooseVideo(links, me.role)
  useEffect(() => {
    if (!may) return
    getMusicCandidates(http, itemId).then((l) => setFound(l.candidates), setFailed)
  }, [http, itemId, may])
  const search = (e: FormEvent) => {
    e.preventDefault()
    getMusicCandidates(http, itemId, { q: q.trim() || undefined }).then((l) => setFound(l.candidates), setFailed)
  }
  const act = async (work: () => Promise<unknown>, done: string) => {
    setBusy(true); setFailed(null)
    try { await work(); toast(done, { tone: 'ok' }); await load() } catch (e) { setFailed(e) }
    setBusy(false)
  }
  const pair = (other: string) => (song ? { songId: itemId, videoId: other } : { songId: other, videoId: itemId })
  const tie = (other: string) => act(() => tieMusic(http, pair(other)), t('Tied'))
  const untie = (l: MusicLinkView) => act(() => untieMusic(http, { song: l.songId, video: l.videoId }), t('Untied'))
  const give = (videoId: string) => act(() => setSongVideo(http, itemId, { itemId: videoId }), t('Saved'))
  const remove = async () => {
    if (!await ask({ title: t('Remove this song’s video?'), body: t('The song has no video until you give it one. Later scans don’t match one again.'), confirm: t('Remove'), danger: true })) return
    await act(() => setSongVideo(http, itemId, {}), t('Removed'))
  }
  const otherOf = (l: MusicLinkView) => (song ? l.video : l.song)
  const tied = new Set((links?.tied ?? []).map((l) => otherOf(l).id))
  return (
    <Dialog title={links && !song ? t('The song of this video') : t('Music videos of this song')} onClose={close} size="wide"
      description={t('What you tie or untie here stays that way, whatever later scans find.')} actions={<Button onClick={close}>{t('Done')}</Button>}>
      {!!failed && <p className="error" role="alert">{why(failed)}</p>}
      {!links ? (!failed && <Spinner />) : <>
        {!links.tied.length && <p role="status">{t('Nothing is tied yet.')}</p>}
        {!!links.tied.length && <>
          <h3>{t('Tied')}</h3>
          <ul className="mu-ties">{links.tied.map((l) => <li key={l.songId + ':' + l.videoId}>
            <Side s={otherOf(l)} />
            {song && <Link className="btn sm ghost" to={playPath(l.videoId)} aria-label={t('Watch the video {title}', { title: l.video.title })} onClick={close}>{t('Watch the video')}</Link>}
            {may && <>
              <Start key={l.syncMs ?? 'none'} link={l} busy={busy} save={(syncMs) => void act(() => tieMusic(http, { songId: l.songId, videoId: l.videoId, ...(syncMs === undefined ? { noSync: true } : { syncMs }) }), t('Saved'))} />
              {!chooses && <Button size="sm" variant="ghost" disabled={busy} onClick={() => void untie(l)}>{t('Untie')}</Button>}
            </>}
          </li>)}</ul>
          {chooses && <Button size="sm" variant="danger" disabled={busy} onClick={() => void remove()}>{t('Remove the video')}</Button>}
        </>}
        {may && !!links.suggested.length && <>
          <h3>{t('Suggested')}</h3>
          <ul className="mu-ties">{links.suggested.map((l) => <li key={l.songId + ':' + l.videoId}>
            <Side s={otherOf(l)} />
            <span className="mu-sub">{t(HOW[l.how] ?? '')}</span>
            <Button size="sm" variant="primary" disabled={busy} onClick={() => void tie(otherOf(l).id)}>{t('Tie')}</Button>
            <Button size="sm" variant="ghost" disabled={busy} onClick={() => void untie(l)}>{t('Not this one')}</Button>
          </li>)}</ul>
        </>}
        {may && <>
          <h3>{song ? t('Find a video') : t('Find a song')}</h3>
          <form className="mu-row" onSubmit={search}>
            <Field label={t('Title or artist')}><Input type="search" value={q} onChange={(e) => setQ(e.target.value)} /></Field>
            <Button type="submit">{t('Search')}</Button>
          </form>
          {found && !found.length && <p role="status">{t('Nothing was found.')}</p>}
          <ul className="mu-ties">{(found ?? []).filter((f) => !tied.has(f.id)).map((f) => <li key={f.id}>
            <Side s={f} />
            {chooses
              ? <Button size="sm" disabled={busy} aria-label={links.tied.length ? t('Change the video to {title}', { title: f.title }) : t('Attach {title}', { title: f.title })} onClick={() => void give(f.id)}>{links.tied.length ? t('Change to this') : t('Attach')}</Button>
              : <Button size="sm" disabled={busy} aria-label={t('Tie {title}', { title: f.title })} onClick={() => void tie(f.id)}>{t('Tie')}</Button>}
          </li>)}</ul>
        </>}
      </>}
    </Dialog>
  )
}

/** Where the song starts in the video, in seconds; empty where the two don't line up. */
function Start({ link, busy, save }: { link: MusicLinkView; busy: boolean; save: (syncMs: number | undefined) => void }) {
  const [value, setValue] = useState(link.syncMs === undefined ? '' : String(link.syncMs / 1000))
  const [bad, setBad] = useState(false)
  const submit = (e: FormEvent) => {
    e.preventDefault()
    const n = Number(value)
    if (value.trim() && !Number.isFinite(n)) return setBad(true)
    setBad(false)
    save(value.trim() ? Math.round(n * 1000) : undefined)
  }
  return (
    <form className="mu-row" onSubmit={submit}>
      <Field label={t('Song starts at (seconds)')}><Input value={value} inputMode="decimal" placeholder={num(0)} onChange={(e) => setValue(e.target.value)} /></Field>
      <Button size="sm" type="submit" disabled={busy}>{t('Save')}</Button>
      {bad && <p className="error" role="alert">{t('Give the start in seconds.')}</p>}
    </form>
  )
}
