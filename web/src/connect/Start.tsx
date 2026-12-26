// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The Connect page before a server is open: the servers used before, and a new one from a file, a link or a QR code.
import { useEffect, useRef, useState, type DragEvent, type FormEvent } from 'react'
import { date, relative, t } from '../i18n'
import { deviceName } from '../app/device'
import { IconCamera } from '../icons'
import { Button } from '../ui/Button'
import { Field, Input } from '../ui/Field'
import { canScan, Scanner } from '../ui/Scanner'
import { forget, forgetEverything, keep, remembered, type Face, type Kept } from './keep'
import { isLink, Link, readFile, readLink, Unreached, type Contents, type Read } from './way'

const why = (e: unknown) => {
  if (!(e instanceof Unreached)) return t('Something went wrong: {what}', { what: String(e) })
  if (e.why === 'noway') return t('No direct way exists between this network and your server’s. Run a relay of your own, or try another network.')
  if (e.why === 'used') return t('This invitation was already used. Ask for a new one.')
  if (e.why === 'expired') return t('This invitation has run out. Ask for a new one.')
  if (e.why === 'wrong') return t('This invitation was taken back, or isn’t whole. Ask for a new one.')
  if (e.why === 'refused') return t('The server didn’t let this browser in. Ask whoever sent you the invitation.')
  return t('Your server didn’t answer. Check that it is on, or try another network.')
}

// iPhones and iPads grey out a file of a kind they don't know, so there every file can be chosen.
// An iPad's browser says it is a Mac, which has no touch screen.
const touchedApple = /iPhone|iPad/.test(navigator.userAgent) || (/Macintosh/.test(navigator.userAgent) && navigator.maxTouchPoints > 1)
const thisBrowser = () => deviceName(touchedApple ? navigator.userAgent.replace('Macintosh', 'iPad') : navigator.userAgent, 60)

const DAY = 86_400_000
function usedAt(at: number): string {
  const days = Math.round((new Date().setHours(0, 0, 0, 0) - new Date(at).setHours(0, 0, 0, 0)) / DAY)
  return days < 7 ? relative(-days, 'day') : date(at, { dateStyle: 'medium' })
}

/** The server's picture and name, in the color its file gives. */
function Server({ face, small }: { face: Face; small?: boolean }) {
  // Only what a picture can be: the file is somebody else's.
  const kind = /^iVBOR/.test(face.picture ?? '') ? 'png' : /^UklGR/.test(face.picture ?? '') ? 'webp' : /^\/9j\//.test(face.picture ?? '') ? 'jpeg' : ''
  const color = /^#[0-9a-f]{6}$/i.test(face.color ?? '') ? face.color : undefined
  return (
    <span className={'cn-face' + (small ? ' small' : '')}>
      <img src={kind ? `data:image/${kind};base64,${face.picture}` : '/icon.svg'} alt="" />
      <bdi ref={(el) => { if (color) el?.style.setProperty('--of', color) }}>{face.called || face.name}</bdi>
    </span>
  )
}

/** One server used before: into it, another name for it, or off the list. */
function Before({ k, busy, connect, rename, drop }: { k: Kept; busy: boolean; connect: () => void; rename: (to: string) => void; drop: () => void }) {
  const [naming, setNaming] = useState<string | null>(null)
  const name = k.called || k.name
  if (naming !== null) return (
    <li>
      <form className="cn-form" onSubmit={(e) => { e.preventDefault(); rename(naming.trim()); setNaming(null) }}>
        <Field label={t('What to call it here')} hint={t('Only this browser uses the name. Empty is its own again.')}>
          <Input value={naming} placeholder={k.name} maxLength={60} autoComplete="off" autoFocus onChange={(e) => setNaming(e.target.value)} />
        </Field>
        <div className="cn-row"><Button type="submit" variant="primary">{t('Save')}</Button><Button onClick={() => setNaming(null)}>{t('Cancel')}</Button></div>
      </form>
    </li>
  )
  return (
    <li>
      <button type="button" className="cn-go" disabled={busy} onClick={connect} aria-label={t('Connect to {name}', { name })}>
        <Server face={k} small />
        {!!k.used && <small>{t('Last used {when}', { when: usedAt(k.used) })}</small>}
      </button>
      <span className="cn-more">
        <Button size="sm" disabled={busy} onClick={() => setNaming(k.called ?? '')} aria-label={t('Rename {name}', { name })}>{t('Rename')}</Button>
        <Button size="sm" disabled={busy} onClick={drop} aria-label={t('Forget {name}', { name })}>{t('Forget')}</Button>
      </span>
    </li>
  )
}

export function Start({ open }: { open: (link: Link) => Promise<void> }) {
  const [kept, setKept] = useState<Kept[]>([])
  const [gone, setGone] = useState<Kept | null>(null)
  const [file, setFile] = useState<{ bytes: Uint8Array; name: string } | null>(null)
  const [locked, setLocked] = useState(false)
  const [password, setPassword] = useState('')
  const [see, setSee] = useState(false)
  const [found, setFound] = useState<Contents | null>(null)
  const [remember, setRemember] = useState(false)
  const [waits, setWaits] = useState('')
  const [typing, setTyping] = useState(false)
  const [scanning, setScanning] = useState(false)
  const [link, setLink] = useState('')
  const [busy, setBusy] = useState('')
  const [said, setSaid] = useState('')
  const [over, setOver] = useState(false)
  const off = useRef<AbortController | null>(null)

  const reload = () => remembered().then(setKept).catch(() => setKept([]))
  useEffect(() => {
    void reload()
    // An invitation in the page's own address, in the part browsers send to nobody. It is a secret: out of the address.
    const { href, hash } = window.location
    if (!isLink(hash)) return
    window.history.replaceState(null, '', '/')
    void take(() => readLink(href))
  }, []) // eslint-disable-line react-hooks/exhaustive-deps

  // Lets the words be drawn before work that takes a moment.
  const painted = () => new Promise((done) => requestAnimationFrame(() => setTimeout(done)))

  async function take(read: () => Promise<Read>, word?: string) {
    setSaid(''); setBusy(t('Reading the invitation…'))
    await painted()
    try {
      const got = await read()
      const c = got.contents
      if (got.locked) setLocked(true)
      else if (!c) setSaid(got.bad === 'NotForBrowsers' ? t('This link has no way in for a browser. Ask for an invitation file, or use the app.') : word ? t('That password doesn’t open this file.') : t('This isn’t an invitation to a server, or it is damaged.'))
      else if (c.kind === 'relay') setSaid(t('This file lets a server use a relay. Open it on the server: Settings, Away from home, Add a relay.'))
      else if (!c.invite) setSaid(t('It has no invitation, so it can’t sign a new device in. Make a file with an invitation on your server.'))
      else if (c.invite.until && c.invite.until * 1000 < Date.now()) setSaid(t('This invitation has run out. Ask for a new one.'))
      else { setFound(c); setLocked(false); setPassword(''); setTyping(false); setLink('') }
    } catch (e) { setSaid(why(e)) }
    setBusy('')
  }

  async function choose(chosen: File | undefined) {
    if (!chosen || busy) return
    setFound(null); setLocked(false); setPassword('')
    // Such a file is small: anything large is something else.
    if (chosen.size > 1_000_000) { setSaid(t('This isn’t an invitation to a server, or it is damaged.')); return }
    const bytes = new Uint8Array(await chosen.arrayBuffer())
    setFile({ bytes, name: chosen.name })
    await take(() => readFile(bytes))
  }

  async function go(make: () => Promise<Link>) {
    setSaid(''); setGone(null); setBusy(t('Connecting…'))
    try {
      const made = await make()
      await made.save()
      await open(made)
    } catch (e) { setSaid(e === LEFT ? '' : why(e)); setBusy(''); setWaits('') }
  }

  const join = (c: Contents) => go(async () => {
    const stop = off.current = new AbortController()
    const made = await Link.enrolled(c, thisBrowser(), (number) => { setWaits(number); setBusy(t('Waiting for a yes…')) }, stop.signal)
    made.remember = remember
    return made
  })
  const leave = () => { off.current?.abort(LEFT); setWaits(''); setBusy('') }
  const drop = async (k: Kept) => { await forget(k.id); setGone(k); await reload() }
  const undo = async (k: Kept) => { await keep(k); setGone(null); await reload() }
  const rename = async (k: Kept, called: string) => { await keep({ ...k, called: called || undefined }); await reload() }
  const reset = () => { setFound(null); setFile(null); setSaid(''); setLocked(false); setPassword('') }

  const onDrop = (e: DragEvent) => { e.preventDefault(); setOver(false); void choose(e.dataTransfer.files[0]) }
  const unlock = (e: FormEvent) => { e.preventDefault(); if (file && !busy) void take(() => readFile(file.bytes, password), password) }
  const paste = (e: FormEvent) => { e.preventDefault(); if (!busy) void take(() => readLink(link)) }
  const invite = found?.invite

  return (
    <main className="cn" onDragOver={(e) => { e.preventDefault(); setOver(true) }} onDragLeave={() => setOver(false)} onDrop={onDrop}>
      <div className="cn-card">
        <p className="cn-brand"><img src="/icon.svg" alt="" width="40" height="40" /><span>Witty<b>Media</b>Server</span></p>

        {waits && found ? <div className="cn-server">
          <h1>{t('Read this number to whoever invited you')}</h1>
          <p className="cn-number" dir="ltr"><span aria-hidden="true">{waits.slice(0, 3)} {waits.slice(3)}</span><span className="sr-only">{waits.split('').join(' ')}</span></p>
          <p>{t('They type it on “{name}” under Settings, Away from home, and you are in. Leave this page open.', { name: found.server.name })}</p>
          <p className="cn-state" role="status">{busy}</p>
          <Button onClick={leave}>{t('Cancel')}</Button>
        </div> : <>
        <h1>{found ? t('Connect to this server?') : t('Connect to your server')}</h1>
        {!found && <p className="cn-promise">{t('Your file stays on this device. Nothing is uploaded to us.')}</p>}

        {(kept.length > 0 || gone) && !found && !locked && (
          <section className="cn-before" aria-labelledby="cn-before">
            <h2 id="cn-before">{t('Used before')}</h2>
            <ul>{kept.map((k) => <Before key={k.id} k={k} busy={!!busy} connect={() => void go(() => Link.again(k))} rename={(to) => void rename(k, to)} drop={() => void drop(k)} />)}</ul>
            {gone && <p className="cn-gone" role="status"><span>{t('{name} is forgotten here.', { name: gone.called || gone.name })}</span> <Button size="sm" onClick={() => void undo(gone)}>{t('Undo')}</Button></p>}
          </section>
        )}

        {!found && !locked && <>
          {kept.length > 0 && <h2>{t('Another server')}</h2>}
          <label className="cn-drop" data-over={over || undefined}>
            {file ? <span>{file.name}</span> : <span className="cn-drop-words">{t('Drop your server’s file here, or choose it')}</span>}
            <span className={'btn cn-choose' + (kept.length ? '' : ' primary')} aria-hidden="true">{t('Choose your server’s file')}</span>
            <input type="file" className="sr-only" accept={touchedApple ? undefined : '.wittyrelay'} disabled={!!busy} aria-label={t('Choose your server’s file')} onChange={(e) => { void choose(e.target.files?.[0]); e.target.value = '' }} />
          </label>
          {scanning ? <Scanner takes={isLink} found={(text) => { setScanning(false); void take(() => readLink(text)) }} close={() => { setScanning(false); setTyping(true) }} />
            : typing ? <form className="cn-form" onSubmit={paste}>
              <Field label={t('Invitation link')} hint={t('It begins with wittymedia:')}>
                <Input value={link} required autoFocus autoComplete="off" autoCapitalize="none" spellCheck={false} dir="ltr" onChange={(e) => setLink(e.target.value)} />
              </Field>
              <div className="cn-row"><Button type="submit" variant="primary" disabled={!!busy}>{t('Open')}</Button></div>
            </form>
              : <div className="cn-row">
                {canScan() && <Button disabled={!!busy} onClick={() => setScanning(true)}><IconCamera size={18} />{t('Scan a QR code')}</Button>}
                <Button disabled={!!busy} onClick={() => setTyping(true)}>{t('Paste a link')}</Button>
              </div>}
          {kept.length === 0 && <p className="muted">{t('Whoever runs the server makes the file or the QR code there: Settings, Away from home, Connect a device.')}</p>}
        </>}

        {locked && !found && (
          <form className="cn-form" onSubmit={unlock}>
            <p><bdi>{file?.name}</bdi></p>
            <Field label={t('The file’s password')} hint={t('Whoever sent you the file has it.')}>
              <Input type={see ? 'text' : 'password'} autoComplete="off" autoCapitalize="none" spellCheck={false} dir="ltr" required autoFocus value={password} onChange={(e) => setPassword(e.target.value)} />
            </Field>
            <label className="cn-check"><input type="checkbox" checked={see} onChange={(e) => setSee(e.target.checked)} /> {t('Show the password')}</label>
            <div className="cn-row">
              <Button type="submit" variant="primary" disabled={!!busy}>{t('Open')}</Button>
              <Button disabled={!!busy} onClick={reset}>{t('Another file')}</Button>
            </div>
          </form>
        )}

        {found && invite && (
          <div className="cn-server">
            <Server face={found.server} />
            <p className="cn-warn">{found.from ? t('This invitation was sent by {person}. Only go on if you know them.', { person: found.from }) : t('Only go on if you know whose server this is.')}</p>
            <ul className="cn-facts">
              {invite.profile && <li>{t('You will be signed in as {name}', { name: invite.profile })}</li>}
              {invite.administrator && <li><b>{t('This makes you an administrator of the server')}</b></li>}
              {invite.asks && <li>{t('Somebody there is asked first, with a number this page shows')}</li>}
              {!!invite.until && <li>{t('Works until {time}', { time: date(invite.until * 1000, { dateStyle: 'medium', timeStyle: 'short' }) })}</li>}
            </ul>
            <label className="cn-check"><input type="checkbox" checked={remember} disabled={!!busy} onChange={(e) => setRemember(e.target.checked)} /> {t('Remember this server in this browser')}</label>
            <p className="muted">{remember ? t('Whoever uses this browser can then open it without the file.') : t('Leave this off on a computer that others use.')}</p>
            <div className="cn-row">
              <Button variant="primary" size="big" disabled={!!busy} onClick={() => void join(found)}>{t('Connect')}</Button>
              <Button size="big" disabled={!!busy} onClick={reset}>{t('Cancel')}</Button>
            </div>
          </div>
        )}

        <p className="cn-state" role="status">{busy || said}</p>
        <p className="cn-small muted">{t('Only open your file on this address or on your own server. Some movies and strict networks work better in the app. Module pages and downloads aren’t offered here.')}</p>
        {kept.length > 0 && !found && <Button size="sm" variant="ghost" disabled={!!busy} onClick={() => void forgetEverything().then(() => window.location.reload())}>{t('Forget everything on this device')}</Button>}
        </>}
      </div>
    </main>
  )
}

const LEFT = Symbol('left')
