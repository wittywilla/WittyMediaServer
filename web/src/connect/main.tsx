// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The website's Connect page: open a server's file, and the same web app runs against that server over an encrypted
// connection from this browser to it. The file is read here; nothing is uploaded.
import { StrictMode, useEffect, useState, type DragEvent, type FormEvent } from 'react'
import { createRoot, type Root } from 'react-dom/client'
import '../styles.css'
import '../design2.css'
import '../ui/ui.css'
import './connect.css'
import { setLanguage, startingLanguage, t } from '../i18n'
import { setElsewhere } from '../elsewhere'
import { deviceName } from '../app/device'
import { carry } from './bridge'
import { forget, forgetEverything, remembered, type Kept } from './keep'
import { workerUrl } from './trusted'
import { Link, Unreached, readFile, type Contents } from './way'
import Strip from './Strip'

/** What stops this page from starting at all, said plainly. */
function cannot(): string | null {
  if (window.top !== window) return t('This page doesn’t work inside another page. Open it by itself.')
  if (!window.isSecureContext || !('serviceWorker' in navigator) || !crypto.subtle) return t('This page needs a secure address (https) and a browser that allows service workers. A private window may not.')
  if (!('RTCPeerConnection' in window)) return t('This browser can’t make a direct connection. Use the app instead.')
  return null
}

const why = (e: unknown) => {
  if (!(e instanceof Unreached)) return t('Something went wrong: {what}', { what: String(e) })
  if (e.why === 'noway') return t('No direct way exists between this network and your server’s. Run a relay of your own, or try another network.')
  if (e.why === 'refused') return t('The server didn’t let this browser in. The invitation may be used up or too old: make a new file on the server.')
  return t('Your server didn’t answer. Check that it is on, and that the file is a new one.')
}

// iPhones and iPads grey out a file of a kind they don't know, so there every file can be chosen.
// An iPad's browser says it is a Mac, which has no touch screen.
const touchedApple = /iPhone|iPad/.test(navigator.userAgent) || (/Macintosh/.test(navigator.userAgent) && navigator.maxTouchPoints > 1)
const thisBrowser = () => deviceName(touchedApple ? navigator.userAgent.replace('Macintosh', 'iPad') : navigator.userAgent, 60)

// Each server's settings in this browser are its own: all servers share this page's address.
function apartFor(server: string) {
  const prefix = `s:${server}:`
  const proto = Storage.prototype
  const { getItem, setItem, removeItem } = proto
  proto.getItem = function (key) { return getItem.call(this, prefix + key) }
  proto.setItem = function (key, value) { setItem.call(this, prefix + key, value) }
  proto.removeItem = function (key) { removeItem.call(this, prefix + key) }
}

async function worker() {
  await navigator.serviceWorker.register(workerUrl())
  await navigator.serviceWorker.ready
  if (!navigator.serviceWorker.controller) await new Promise((done) => navigator.serviceWorker.addEventListener('controllerchange', done, { once: true }))
}

async function open(link: Link, gone: Root) {
  await worker()
  carry(link)
  apartFor(link.id)
  setElsewhere()
  gone.unmount()
  document.getElementById('connect')!.remove()
  const strip = document.body.appendChild(document.createElement('div'))
  createRoot(strip).render(<StrictMode><Strip link={link} /></StrictMode>)
  // The app is served from here, and asks the server for everything else. Its address is the server's home.
  window.history.replaceState(null, '', '/')
  await import('../app/main')
}

function Connect({ root }: { root: Root }) {
  const [kept, setKept] = useState<Kept[]>([])
  const [file, setFile] = useState<{ bytes: Uint8Array; name: string } | null>(null)
  const [locked, setLocked] = useState(false)
  const [password, setPassword] = useState('')
  const [found, setFound] = useState<Contents | null>(null)
  const [remember, setRemember] = useState(false)
  const [busy, setBusy] = useState('')
  const [said, setSaid] = useState('')
  const [over, setOver] = useState(false)

  useEffect(() => { void remembered().then(setKept).catch(() => setKept([])) }, [])

  // Lets the words be drawn before work that takes a moment.
  const painted = () => new Promise((done) => requestAnimationFrame(() => setTimeout(done)))

  async function read(bytes: Uint8Array, word?: string) {
    setSaid(''); setBusy(t('Reading the file…'))
    await painted()
    try {
      const got = await readFile(bytes, word)
      if (got.locked) setLocked(true)
      else if (got.contents) { setFound(got.contents); setLocked(false) }
      else setSaid(word ? t('That password doesn’t open this file.') : t('This isn’t a server’s file, or it is damaged.'))
    } catch (e) { setSaid(why(e)) }
    setBusy('')
  }

  async function choose(chosen: File | undefined) {
    if (!chosen) return
    setFound(null); setLocked(false); setPassword('')
    // Such a file is small: anything large is something else.
    if (chosen.size > 1_000_000) { setSaid(t('This isn’t a server’s file, or it is damaged.')); return }
    const bytes = new Uint8Array(await chosen.arrayBuffer())
    setFile({ bytes, name: chosen.name })
    await read(bytes)
  }

  async function go(make: () => Promise<Link>) {
    setSaid(''); setBusy(t('Connecting…'))
    try {
      const link = await make()
      await link.save()
      await open(link, root)
    } catch (e) { setSaid(why(e)); setBusy('') }
  }

  const drop = (e: DragEvent) => { e.preventDefault(); setOver(false); void choose(e.dataTransfer.files[0]) }
  const unlock = (e: FormEvent) => { e.preventDefault(); if (file) void read(file.bytes, password) }

  return (
    <main className="cn" onDragOver={(e) => { e.preventDefault(); setOver(true) }} onDragLeave={() => setOver(false)} onDrop={drop}>
      <div className="cn-card">
        <p className="cn-brand"><img src="/icon.svg" alt="" width="40" height="40" /><span>Witty<b>Media</b>Server</span></p>
        <h1>{t('Connect to your server')}</h1>
        <p className="cn-promise">{t('Your file stays on this device. Nothing is uploaded to us.')}</p>
        {!found && kept.length === 0 && <p className="muted">{t('Make the file on your server: Settings, Away from home, then “Make a file”.')}</p>}

        {kept.length > 0 && !found && (
          <ul className="cn-kept" aria-label={t('Remembered servers')}>
            {kept.map((k) => (
              <li key={k.id}>
                <button type="button" className="btn primary" disabled={!!busy} onClick={() => void go(() => Link.again(k))}>{t('Connect to {name}', { name: k.name })}</button>
                <button type="button" className="btn" disabled={!!busy} onClick={() => void forget(k.id).then(() => setKept((all) => all.filter((x) => x.id !== k.id)))}>{t('Forget')}</button>
              </li>
            ))}
          </ul>
        )}

        {!found && (
          <label className="cn-drop" data-over={over || undefined}>
            {file ? <span>{file.name}</span> : <span className="cn-drop-words">{t('Drop your server’s file here, or choose it')}</span>}
            <span className="btn primary cn-choose" aria-hidden="true">{t('Choose your server’s file')}</span>
            <input type="file" className="sr-only" accept={touchedApple ? undefined : '.wittyrelay'} disabled={!!busy} aria-label={t('Choose your server’s file')} onChange={(e) => void choose(e.target.files?.[0])} />
          </label>
        )}

        {locked && !found && (
          <form className="cn-row" onSubmit={unlock}>
            <label htmlFor="cn-password">{t('The file’s password')}</label>
            <input id="cn-password" className="input" type="password" autoComplete="off" required autoFocus value={password} onChange={(e) => setPassword(e.target.value)} />
            <button type="submit" className="btn primary" disabled={!!busy}>{t('Open')}</button>
          </form>
        )}

        {found && (
          <div className="cn-server">
            <p>{t('This file is for the server “{name}”.', { name: found.server.name })}</p>
            {!found.invite && <p>{t('It has no invitation, so it can’t sign a new device in. Make a file with an invitation on your server.')}</p>}
            <label className="cn-check"><input type="checkbox" checked={remember} onChange={(e) => setRemember(e.target.checked)} /> {t('Remember this device')}</label>
            {remember && <p className="muted">{t('Leave this off on a computer that others use.')}</p>}
            <div className="cn-row">
              <button type="button" className="btn primary" disabled={!!busy || !found.invite} onClick={() => void go(async () => { const link = await Link.enrolled(found, thisBrowser()); link.remember = remember; return link })}>{t('Connect')}</button>
              <button type="button" className="btn" disabled={!!busy} onClick={() => { setFound(null); setFile(null) }}>{t('Another file')}</button>
            </div>
          </div>
        )}

        <p className="cn-state" role="status">{busy || said}</p>
        <p className="cn-small muted">{t('Only open your file on this address or on your own server. Some movies and strict networks work better in the app. Module pages and downloads aren’t offered here.')}</p>
        {kept.length > 0 && <button type="button" className="btn" onClick={() => void forgetEverything().then(() => window.location.reload())}>{t('Forget everything on this device')}</button>}
      </div>
    </main>
  )
}

void setLanguage(startingLanguage()).catch(() => undefined).finally(() => {
  const root = createRoot(document.getElementById('connect')!)
  const no = cannot()
  root.render(<StrictMode>{no ? <main className="cn"><div className="cn-card"><h1>{t('Connect to your server')}</h1><p role="alert">{no}</p></div></main> : <Connect root={root} />}</StrictMode>)
})
