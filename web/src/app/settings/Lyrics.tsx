// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { Fragment, useEffect, useRef, useState, type ReactNode } from 'react'
import { Link } from 'react-router-dom'
import { num, t, tn, tx } from '../../i18n'
import { IconCheck } from '../../icons'
import { Button, LinkButton } from '../../ui/Button'
import { Input, Select, Switch } from '../../ui/Field'
import { Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import {
  changeSettings, clearLyricsCache, getKaraokeSeparator, getKaraokeStatus, getSettings, installKaraokeSeparator, removeKaraokeSeparator,
  type KaraokeSeparator, type KaraokeStatus, type Settings, type SettingsChange,
} from '../api/client.generated'
import { useHashTarget } from './form'
import { useChanges } from '../events'
import { Failed } from '../api/http'
import { focusInvalid, useReload } from '../forms'
import { useSession } from '../session'
import { Bar, LoadFailed, PageHead, Row, SaveBar, Section, Spinner, Tick } from '../ui/parts'
import { why } from '../words'

// Lyrics from online, and what karaoke is made with. Looking anything up is off until the owner agrees, here or in
// first-time setup, and this is where it says exactly what goes where. What is beside the music and in its tags works
// anyway, with nothing sent anywhere.

// What the save bar keeps, by the server's names. lyricsOnline is a setting of its own; the rest are among the named
// values. The key is never read back (keySet only says whether one is saved), so it is kept beside these.
const KEPT = ['lyricsOnline', 'musicInfoOnline', 'lyricsLrclib', 'lyricsMirror', 'karaokeAuto', 'karaokeCacheMB', 'karaokeLibrary', 'karaokeDevice'] as const
type Kept = {
  lyricsOnline: boolean
  musicInfoOnline: boolean
  lyricsLrclib: boolean
  lyricsMirror: string
  karaokeAuto: string
  karaokeCacheMB: number
  karaokeLibrary: string
  karaokeDevice: string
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
  karaokeLibrary: word(s.values.karaokeLibrary, 'off'),
  karaokeDevice: word(s.values.karaokeDevice, 'auto'),
  keySet: s.secretsSet.includes('lyricsMusixmatchKey'),
})
const same = (a: Kept, b: Kept) => KEPT.every((k) => a[k] === b[k])
// The longest the server takes.
const MIRROR_MAX = 300
const KEY_MAX = 500

const oneDecimal = (n: number) => num(n, { minimumFractionDigits: 1, maximumFractionDigits: 1 })
const gigabytes = (mb: number) => t('{size} GB', { size: oneDecimal(mb / 1000) })
const bytes = (n: number) => (n >= 1 << 30 ? t('{size} GB', { size: oneDecimal(n / (1 << 30)) }) : t('{size} MB', { size: Math.round(n / (1 << 20)) }))

// A translated sentence with links in it: each {name} in the text is replaced by links[name].
const linked = (text: string, links: Record<string, ReactNode>) => text.split(/(\{\w+\})/).map((part, i) => {
  const m = /^\{(\w+)\}$/.exec(part)
  return m && links[m[1]] !== undefined ? <Fragment key={i}>{links[m[1]]}</Fragment> : part
})
const out = (href: string, name: string) => <a href={href} target="_blank" rel="noreferrer">{name}</a>

// What the server found to separate songs with, in a sentence.
function found(k: KaraokeStatus): string {
  const sep = k.separator
  if (sep.available && !sep.usable) return t('{name} found, but this machine is too small to run it in a sensible time, so songs use the quick method.', { name: sep.name })
  if (sep.available) {
    const name = sep.name + (sep.version ? ` ${sep.version}` : '')
    return (sep.source === 'config' ? t('{name} is set in the server’s configuration.', { name }) : sep.source === 'installed' ? t('{name} is installed.', { name }) : t('{name} found on this machine.', { name }))
      + ' ' + t('Songs are separated properly, one at a time, when nothing else needs the processor.')
  }
  return k.approximate
    ? t('Not installed. Songs use the quick method, which turns the singer down but can’t remove them.')
    : t('Not installed, and FFmpeg is missing too, so karaoke versions can’t be made.')
}

export function LyricsAndKaraoke() {
  const { http } = useSession()
  const { value: saved, failed, reload } = useReload(() => getSettings(http))
  useChanges(['server'], reload)
  const again = useRef(false)
  const status = useReload(() => { const look = again.current; again.current = false; return getKaraokeStatus(http, look ? { look } : undefined) })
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
  const lookAgain = () => { again.current = true; status.reload() }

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
  const never = draft.karaokeAuto === 'never'
  const separator = !!kar?.separator.available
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
        <Row label={t('Vocal separation')} desc={kar ? found(kar) : status.failed ? why(status.failed) : t('Looking…')}>
          <Button size="sm" onClick={lookAgain}>{t('Look again')}</Button>
        </Row>
        <Demucs changed={lookAgain} device={draft.karaokeDevice} setDevice={(v) => put({ karaokeDevice: v })} />
        <Row label={t('Make karaoke versions automatically')} desc={t('When someone opens karaoke on a song, the server makes a version with the singer turned down: a quick one in a few seconds, and a properly separated one behind it if a separator is installed. Nothing is written beside your music.')}>
          <Select aria-label={t('Make karaoke versions automatically')} value={draft.karaokeAuto} onChange={(e) => put({ karaokeAuto: e.target.value })} options={[
            { value: 'auto', label: t('Automatically') },
            { value: 'admin', label: t('Only when an admin asks') },
            { value: 'never', label: t('Never') },
          ]} />
        </Row>
        <Row label={t('Space for karaoke versions')} desc={(kar ? tn('Using {size} for {count} song.', 'Using {size} for {count} songs.', kar.songs, { size: bytes(kar.usedBytes) }) + ' ' : '') + t('When it’s full, the ones sung longest ago are cleared, and made again when someone wants them.')}>
          <Select aria-label={t('Space for karaoke versions')} value={String(draft.karaokeCacheMB)} onChange={(e) => put({ karaokeCacheMB: Number(e.target.value) })} options={spaces(draft.karaokeCacheMB)} />
        </Row>
        <Row label={t('Separate the whole library ahead of time')} desc={separator
          ? t('Off unless you choose it. Songs are separated one at a time, only while nothing else is being made and nobody is watching or listening to something it would slow, and it stops when the space for karaoke versions is 80% full, so it never clears songs people sang to make room. Without it, a song is separated the first time someone opens karaoke on it.')
          : t('Needs a separator: install Demucs above. Until then a song is made into a karaoke version the first time someone opens karaoke on it.')}>
          <Select aria-label={t('Separate the whole library ahead of time')} value={draft.karaokeLibrary} disabled={never || !separator} onChange={(e) => put({ karaokeLibrary: e.target.value })} options={[
            { value: 'off', label: t('Off') },
            { value: 'idle', label: t('When the server is idle') },
          ]} />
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

// ---------------------------------------------------------------- Demucs

const REPEAT_MS = 2000

/**
 * Demucs with one press: what will be downloaded and from where, said before it starts; progress while it runs; and once
 * it is in, how much room it takes, what it runs on and a way to take it out again. Settings and first-time setup show it.
 */
export function Demucs({ changed, device, setDevice }: { changed?: () => void; device?: string; setDevice?: (device: string) => void }) {
  const { http } = useSession()
  const { value: sep, failed, reload, set } = useReload(() => getKaraokeSeparator(http))
  const [asking, setAsking] = useState(false)
  const [busy, setBusy] = useState(false)
  const running = !!sep?.install.running
  const ran = useRef(false)
  const told = useRef(changed)
  told.current = changed
  // While it installs, it is asked every two seconds; when it ends, the page's other lines catch up.
  useEffect(() => {
    if (!running) {
      if (ran.current) told.current?.()
      ran.current = false
      return
    }
    ran.current = true
    const timer = window.setInterval(reload, REPEAT_MS)
    return () => window.clearInterval(timer)
  }, [running, reload])

  const label = t('Demucs for karaoke')
  if (!sep) return failed ? <Row label={label} desc={why(failed)}><Button size="sm" onClick={reload}>{t('Try again')}</Button></Row> : null
  const nameOf = (id: string) => (id === 'cpu' ? t('The processor') : sep.choices.find((c) => c.accel === id)?.name ?? id)
  const remove = async () => {
    setBusy(true)
    try { set(await removeKaraokeSeparator(http)); toast(running ? t('Install stopped') : t('Demucs removed')); changed?.() } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false) }
  }

  if (sep.installed) {
    const ins = sep.installed
    const words = ins.accel !== 'cpu'
      ? t('Demucs {version} with its {model} model, running on {device}, and on the processor for any song the card can’t manage, taking {size} in the server’s own folder. Its licenses, and those of everything installed with it, are in {about}.')
      : t('Demucs {version} with its {model} model, running on {device}, taking {size} in the server’s own folder. Its licenses, and those of everything installed with it, are in {about}.')
    return (
      <>
        <Row label={label} desc={linked(words, { version: ins.version, model: ins.model, device: nameOf(ins.accel), size: bytes(ins.sizeBytes), about: <Link to="/settings/licenses">{t('Open-source licenses')}</Link> })}>
          <Button size="sm" busy={busy} onClick={() => void remove()}>{t('Remove')}</Button>
        </Row>
        {setDevice && ins.choices.length > 1 && (
          <Row label={t('Runs on')} desc={t('Automatic uses the fastest that passed its test when Demucs was installed. Another choice is used from the next song.')}>
            <Select aria-label={t('What Demucs runs on')} value={device ?? 'auto'} onChange={(e) => setDevice(e.target.value)} options={[
              { value: 'auto', label: t('Automatic ({device})', { device: nameOf(ins.auto) }) },
              ...ins.choices.map((c) => ({ value: c, label: nameOf(c) })),
            ]} />
          </Row>
        )}
      </>
    )
  }
  if (!sep.supported) return <Row label={label} desc={tx(sep.why)}><span className="muted">{t('Not available here')}</span></Row>
  const best = sep.choices.find((c) => c.accel === sep.accel)
  if (running) {
    return (
      <Row stack label={label} desc={<>{sep.install.phase ? tx(sep.install.phase) : t('Starting')}… {t('This takes a while: up to {size} is downloaded. Songs use the quick version until it’s done.', { size: gigabytes(best?.downloadMb ?? 0) })}</>}>
        <Bar value={sep.install.percent} label={t('Installing Demucs')} />
        <Button size="sm" busy={busy} onClick={() => void remove()}>{t('Stop')}</Button>
      </Row>
    )
  }
  const card = sep.accel !== 'cpu'
  return (
    <Row stack label={label} desc={<>
      {linked(t('Installs {Demucs} (MIT license), the best of the separators, so karaoke versions are properly separated: the voice taken out cleanly, and drums, bass and the rest as parts of their own.'), { Demucs: out('https://github.com/facebookresearch/demucs', 'Demucs') })}{' '}
      {card ? t('This server has {device}, so songs are separated there, in well under a minute each, and on the processor if the card can’t manage one.', { device: nameOf(sep.accel) }) : <>{sep.whyProcessor && tx(sep.whyProcessor)} {t('A song takes a few minutes there, one at a time, when nothing else needs it.')}</>}
      {sep.install.failed && <> <strong>{t('The last try failed:')}</strong> {tx(sep.install.failed)}</>}
    </>}>
      <Button size="sm" variant="primary" onClick={() => setAsking(true)}>{t('Install Demucs…')}</Button>
      {asking && <InstallDialog sep={sep} nameOf={nameOf} close={() => setAsking(false)} started={(now) => { set(now); setAsking(false) }} />}
    </Row>
  )
}

function InstallDialog({ sep, nameOf, close, started }: { sep: KaraokeSeparator; nameOf: (id: string) => string; close: () => void; started: (now: KaraokeSeparator) => void }) {
  const { http } = useSession()
  // The graphics card when there is one Demucs can use: on unless turned off here.
  const [useCard, setUseCard] = useState(sep.accel !== 'cpu')
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState('')
  const accel = useCard ? sep.accel : 'cpu'
  const size = (id: string) => gigabytes(sep.choices.find((c) => c.accel === id)?.downloadMb ?? 0)
  const packages = `demucs ${sep.demucs}, torch`
  const device = nameOf(sep.accel)
  const install = async () => {
    setBusy(true); setFailure('')
    try { started(await installKaraokeSeparator(http, { accel })) } catch (e) { setFailure(why(e)); setBusy(false) }
  }
  return (
    <Dialog title={t('Install Demucs')} onClose={close}
      actions={<><Button variant="ghost" onClick={close}>{t('Cancel')}</Button><Button variant="primary" busy={busy} onClick={() => void install()}>{t('Download and install')}</Button></>}>
      <div className="sep-confirm">
        {sep.accel !== 'cpu' && <Tick checked={useCard} onChange={setUseCard} title={t('Use {device}', { device })} text={t('(on by default; off is a smaller download, {size}, and slower songs)', { size: size('cpu') })} />}
        <p>{t('Your server will download about {size} into its own folder, which backups leave out:', { size: size(accel) })}</p>
        <ul>
          <li>{linked(t('{uv} {version}, an installer (MIT or Apache-2.0), from GitHub, checked against a fingerprint the server carries'), { uv: out('https://github.com/astral-sh/uv', 'uv'), version: sep.uv })}</li>
          <li>{t('Python {version} (PSF license), through uv, which checks it', { version: sep.python })}</li>
          <li>{accel === 'cpu'
            ? t('{packages}: Demucs and PyTorch (BSD license) built for the processor, from PyPI and pytorch.org', { packages })
            : accel === 'cuda'
              ? t('{packages}: Demucs and PyTorch (BSD license) built for {device}, from PyPI and pytorch.org, with the CUDA libraries it needs (NVIDIA’s license)', { packages, device })
              : t('{packages}: Demucs and PyTorch (BSD license) built for {device}, from PyPI and pytorch.org', { packages, device })}</li>
          <li>{t('The {model} model, from Demucs’s makers', { model: sep.model })}</li>
          {accel === 'dml' && <li>{t('{packages}: ONNX Runtime with DirectML (MIT license) and onnx (Apache-2.0), from PyPI, checked against fingerprints the server carries, for this card. The model is converted for it here, on this machine.', { packages: 'onnxruntime-directml, onnx' })}</li>}
        </ul>
        <p>{t('Nothing about you or your music is sent. Every license is listed in Settings, About once it’s in, and Remove takes it all out again.')}</p>
        {failure && <div className="error" role="alert">{failure}</div>}
      </div>
    </Dialog>
  )
}
