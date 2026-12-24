// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { Fragment, useEffect, useRef, useState, type ReactNode } from 'react'
import { num, t, tn, tx } from '../../i18n'
import { IconCheck } from '../../icons'
import { Button, LinkButton } from '../../ui/Button'
import { Input, Select, Switch } from '../../ui/Field'
import { toast } from '../../ui/Toast'
import {
  changeSettings, clearLyricsCache, getKaraokeStatus, getSettings, type Settings, type SettingsChange,
} from '../api/client.generated'
import { useHashTarget } from './form'
import { useChanges } from '../events'
import { Failed } from '../api/http'
import { focusInvalid, useReload } from '../forms'
import { useSession } from '../session'
import { LoadFailed, PageHead, Row, SaveBar, Section, Spinner } from '../ui/parts'
import { why } from '../words'
import { waysOf, type VoiceWay } from '../music/ways'

// Lyrics from online, and what karaoke is made with. Looking anything up is off until the owner agrees, here or in
// first-time setup, and this is where it says exactly what goes where. What is beside the music and in its tags works
// anyway, with nothing sent anywhere.

// What the save bar keeps, by the server's names. lyricsOnline is a setting of its own; the rest are among the named
// values. The key is never read back (keySet only says whether one is saved), so it is kept beside these.
const KEPT = ['lyricsOnline', 'musicInfoOnline', 'lyricsLrclib', 'lyricsMirror', 'karaokeAuto', 'karaokeCacheMB'] as const
type Kept = {
  lyricsOnline: boolean
  musicInfoOnline: boolean
  lyricsLrclib: boolean
  lyricsMirror: string
  karaokeAuto: string
  karaokeCacheMB: number
  keySet: boolean
}
// A value of the wrong kind counts as unset, so the server's own starting value is shown.
const flag = (v: unknown, unset: boolean) => (typeof v === 'boolean' ? v : unset)
const word = (v: unknown, unset: string) => (typeof v === 'string' ? v : unset)
const keptOf = (s: Settings): Kept => ({
  lyricsOnline: s.lyricsOnline,
  musicInfoOnline: s.musicInfoOnline,
  lyricsLrclib: flag(s.values.lyricsLrclib, true),
  lyricsMirror: word(s.values.lyricsMirror, ''),
  karaokeAuto: word(s.values.karaokeAuto, 'auto'),
  karaokeCacheMB: typeof s.values.karaokeCacheMB === 'number' ? s.values.karaokeCacheMB : 2048,
  keySet: s.secretsSet.includes('lyricsMusixmatchKey'),
})
const same = (a: Kept, b: Kept) => KEPT.every((k) => a[k] === b[k])
// The longest the server takes.
const MIRROR_MAX = 300
const KEY_MAX = 500

const oneDecimal = (n: number) => num(n, { minimumFractionDigits: 1, maximumFractionDigits: 1 })
const bytes = (n: number) => (n >= 1 << 30 ? t('{size} GB', { size: oneDecimal(n / (1 << 30)) }) : t('{size} MB', { size: Math.round(n / (1 << 20)) }))

// A translated sentence with links in it: each {name} in the text is replaced by links[name].
const linked = (text: string, links: Record<string, ReactNode>) => text.split(/(\{\w+\})/).map((part, i) => {
  const m = /^\{(\w+)\}$/.exec(part)
  return m && links[m[1]] !== undefined ? <Fragment key={i}>{links[m[1]]}</Fragment> : part
})
const out = (href: string, name: string) => <a href={href} target="_blank" rel="noreferrer">{name}</a>

export function LyricsAndKaraoke() {
  const { http } = useSession()
  const { value: saved, failed, reload } = useReload(() => getSettings(http))
  useChanges(['server'], reload)
  const status = useReload(() => getKaraokeStatus(http))
  const [draft, setDraft] = useState<Kept | null>(null)
  // The new key as it is typed; null while the saved one stays.
  const [key, setKey] = useState<string | null>(null)
  const [failure, setFailure] = useState('')
  const [mirrorWrong, setMirrorWrong] = useState('')
  const [busy, setBusy] = useState(false)
  const was = useRef<Kept | null>(null)
  const form = useRef<HTMLFormElement>(null)

  // What the server says replaces the draft, unless the person is in the middle of changing it.
  useEffect(() => {
    if (!saved) return
    const before = was.current
    const now = keptOf(saved)
    was.current = now
    setDraft((d) => (!d || !before || same(d, before) ? now : { ...d, keySet: now.keySet }))
  }, [saved])

  useHashTarget(!!draft)

  if (failed && !saved) return <LoadFailed what={t('Settings')} why={why(failed)} retry={reload} />
  if (!saved || !draft) return <Spinner />
  const kept = keptOf(saved)
  const dirty = !same(draft, kept) || !!key?.trim()
  const put = (change: Partial<Kept>) => setDraft({ ...draft, ...change })

  const save = async () => {
    setFailure(''); setMirrorWrong('')
    // Only what changed goes: the server keeps the rest as it is.
    const change: SettingsChange = {}
    const values: Record<string, unknown> = {}
    for (const k of KEPT) {
      if (draft[k] === kept[k]) continue
      if (k === 'lyricsOnline') change.lyricsOnline = draft.lyricsOnline
      else if (k === 'musicInfoOnline') change.musicInfoOnline = draft.musicInfoOnline
      else values[k] = k === 'lyricsMirror' ? draft.lyricsMirror.trim() : draft[k]
    }
    if (key?.trim()) values.lyricsMusixmatchKey = key.trim()
    if (Object.keys(values).length) change.values = values
    setBusy(true)
    try {
      const now = keptOf(await changeSettings(http, change))
      was.current = now
      setDraft(now); setKey(null)
      reload(); status.reload()
      toast(t('Settings saved'))
    } catch (e) {
      if (e instanceof Failed && e.field === '/values/lyricsMirror') { setMirrorWrong(why(e)); focusInvalid(form.current) } else setFailure(why(e))
    } finally {
      setBusy(false)
    }
  }
  const takeKeyAway = async () => {
    try { await changeSettings(http, { values: { lyricsMusixmatchKey: '' } }); setKey(null); reload(); toast(t('Saved')) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }

  const online = draft.lyricsOnline
  const kar = status.value
  const ways = waysOf(kar)
  return (
    <form ref={form} noValidate onSubmit={(e) => { e.preventDefault(); if (dirty && !busy) void save() }}>
      <PageHead title={t('Lyrics and karaoke')} desc={t('A .lrc file beside a song and the lyrics in its tags are always used first, with nothing sent anywhere. These add what they don’t have.')}
        actions={<LinkButton size="sm" to="/help/lyrics-karaoke">{t('Help')}</LinkButton>} />
      <Section id="lyrics" title={t('Lyrics')}>
        <Row label={t('Find lyrics online')} desc={linked(t('Timed lyrics from {LRCLIB}, a free and open database. Only when someone opens the lyrics of a song with none of its own, your server sends LRCLIB that song’s artist, title, album and length. Never a file name, or who’s listening. Answers are kept in the cache on this server, aren’t shared, and don’t go into backups. The words belong to their writers.'), { LRCLIB: out('https://lrclib.net', 'LRCLIB') })}>
          <Switch label={t('Find lyrics online')} checked={online} onChange={(v) => put({ lyricsOnline: v })} />
        </Row>
        <Row label={t('Use LRCLIB’s public service')} desc={t('Turn this off if you only want to use your own server or a key below.')}>
          <Switch label={t('Use LRCLIB’s public service')} disabled={!online} checked={draft.lyricsLrclib} onChange={(v) => put({ lyricsLrclib: v })} />
        </Row>
        <Row stack label={t('Your own LRCLIB server')} desc={t('Optional. LRCLIB is open source, and a copy can run on your own network, so the look-ups stay at home. It’s asked first.')}>
          <Input type="url" aria-label={t('Address of your LRCLIB server')} disabled={!online} placeholder="http://192.168.1.20:3300" value={draft.lyricsMirror} spellCheck={false} autoComplete="off" dir="ltr"
            maxLength={MIRROR_MAX} aria-invalid={mirrorWrong ? true : undefined} aria-describedby={mirrorWrong ? 'lyrics-mirror-wrong' : undefined} onChange={(e) => { setMirrorWrong(''); put({ lyricsMirror: e.target.value }) }} />
          {mirrorWrong && <div className="ui-field-error" id="lyrics-mirror-wrong" role="alert">{mirrorWrong}</div>}
        </Row>
        <Row stack label={t('Musixmatch key')} desc={linked(t('Optional and paid. {Musixmatch} only gives whole lyrics on its paid plans; the free plan is refused and that’s what’s shown. Your key is kept on this server. It’s asked before LRCLIB, and is told the song’s artist, title and length.'), { Musixmatch: out('https://developer.musixmatch.com', 'Musixmatch') })}>
          {draft.keySet && key === null
            ? <div className="saved-key">
                <span className="saved-key-mark"><IconCheck size={16} /> {t('Key saved')}</span>
                <Button size="sm" disabled={!online} aria-label={t('Change the {name} key', { name: 'Musixmatch' })} onClick={() => setKey('')}>{t('Change')}</Button>
                <Button size="sm" variant="ghost" aria-label={t('Remove {name}', { name: t('Musixmatch key') })} onClick={() => void takeKeyAway()}>{t('Remove')}</Button>
              </div>
            : <div className="set-key">
                <Input aria-label={t('Musixmatch key')} disabled={!online} placeholder={t('API key')} value={key ?? ''} spellCheck={false} autoComplete="off" autoFocus={key !== null && draft.keySet} dir="ltr"
                  maxLength={KEY_MAX} onChange={(e) => setKey(e.target.value)} />
                {draft.keySet && <Button size="sm" variant="ghost" onClick={() => setKey(null)}>{t('Keep the saved key')}</Button>}
              </div>}
        </Row>
        <Forget />
      </Section>
      <Section id="music-info" title={t('Music information')}>
        <Row label={t('Music information online')} desc={t('Looks up what is known about your artists, which tells that service their names. Where it came from is credited on the artist’s page.')}>
          <Switch label={t('Music information online')} checked={draft.musicInfoOnline} onChange={(v) => put({ musicInfoOnline: v })} />
        </Row>
      </Section>
      <Section title={t('Karaoke')}>
        {!!ways.length && <Row stack label={t('Ways to remove the voice')}><VoiceWays ways={ways} /></Row>}
        {!kar && !!status.failed && <p className="error" role="alert">{why(status.failed)}</p>}
        <Row label={t('Make karaoke versions automatically')} desc={t('When someone opens karaoke on a song, the server makes a version with the singer turned down. Nothing is written beside your music.')}>
          <Select aria-label={t('Make karaoke versions automatically')} value={draft.karaokeAuto} onChange={(e) => put({ karaokeAuto: e.target.value })} options={[
            { value: 'auto', label: t('Automatically') },
            { value: 'admin', label: t('Only when an admin asks') },
            { value: 'never', label: t('Never') },
          ]} />
        </Row>
        <Row label={t('Space for karaoke versions')} desc={(kar ? tn('Using {size} for {count} song.', 'Using {size} for {count} songs.', kar.songs, { size: bytes(kar.usedBytes) }) + ' ' : '') + t('When it’s full, the ones sung longest ago are cleared, and made again when someone wants them.')}>
          <Select aria-label={t('Space for karaoke versions')} value={String(draft.karaokeCacheMB)} onChange={(e) => put({ karaokeCacheMB: Number(e.target.value) })} options={spaces(draft.karaokeCacheMB)} />
        </Row>
      </Section>
      {failure && <div className="error" role="alert">{failure}</div>}
      <SaveBar dirty={dirty} busy={busy} save={() => void save()} discard={() => { setDraft(kept); setKey(null); setFailure(''); setMirrorWrong('') }} />
    </form>
  )
}

// The sizes to choose from, with the one that is set when another app chose something else.
const SPACES = [512, 2048, 10240, 51200]
function spaces(now: number) {
  const all = SPACES.includes(now) ? SPACES : [...SPACES, now].sort((a, b) => a - b)
  return all.map((mb) => ({ value: String(mb), label: mb >= 1024 ? t('{size} GB', { size: num(mb / 1024, { maximumFractionDigits: 1 }) }) : t('{size} MB', { size: mb === 512 ? 500 : mb }) }))
}

function Forget() {
  const { http } = useSession()
  const [done, setDone] = useState(false)
  const forget = async () => {
    try { await clearLyricsCache(http); setDone(true); toast(t('Lyrics from online forgotten')) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  return (
    <Row label={t('Lyrics kept from online')} desc={t('Forget everything fetched so far. Corrections made on this server are kept.')}>
      <Button size="sm" disabled={done} onClick={() => void forget()}>{done ? <><IconCheck size={16} /> {t('Forgotten')}</> : t('Forget them')}</Button>
    </Row>
  )
}

// ---------------------------------------------------------------- Ways to remove the voice

/**
 * The ways the singer can be taken out, as the server lists them, for settings and first-time setup. No setting chooses
 * between them, so they are not controls. One that can't be used is greyed and says why.
 */
export function VoiceWays({ ways }: { ways: VoiceWay[] }) {
  return (
    <ul className="voice-ways" aria-label={t('Ways to remove the voice')}>
      {ways.map((w) => (
        <li key={w.id} className={w.available ? undefined : 'voice-way-off'}>
          <strong>{tx(w.name)}</strong>
          {!w.available && w.reason && <small>{tx(w.reason)}</small>}
          {w.id === 'ai' && <small>{t('Coming later')}</small>}
        </li>
      ))}
    </ul>
  )
}
