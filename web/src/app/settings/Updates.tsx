// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { lazy, Suspense, useEffect, useRef, useState } from 'react'
import { WebLink } from '../../components/WebLink'
import '../../help/help.css'
import { bidi, date, t, tx } from '../../i18n'
import { IconCopy, IconDownload } from '../../icons'
import { Button } from '../../ui/Button'
import { Switch } from '../../ui/Field'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { applyUpdate, changeSettings, checkForUpdate, fetchUpdateInstaller, getSettings, getUpdate, type BeforeUpdate, type UpdateChange, type UpdateInstaller, type UpdateStatus } from '../api/client.generated'
import { BASE } from '../api/http'
import { useReload } from '../forms'
import { useSession } from '../session'
import { Bar, LoadFailed, PageHead, Row, Section, Spinner } from '../ui/parts'
import { fileSize, why } from '../words'

// Updates: what is installed, what GitHub has, what changed since, and the one way this copy updates. A copy that can
// replace its own files does it with one press; one that a package or installer owns gets that installer, checked the
// same way, for the administrator to run; a container gets the commands that pull the new image.

// The help pages' Markdown reader, which can't let notes act as HTML. Read only when there are notes to show.
const Notes = lazy(() => import('./Notes'))

const ACTIVE = ['downloading', 'verifying', 'installing', 'restarting']
const POLL_MS = 1000
const SLOW_MS = 180_000

export function Updates() {
  const { http } = useSession()
  const { value: st, failed, reload, set } = useReload(() => getUpdate(http))
  const [checking, setChecking] = useState(false)
  const [asking, setAsking] = useState(false)
  const [slow, setSlow] = useState(false)
  const title = t('Updates')

  // While it installs: follow it, then wait for the new version, which has a new page.
  const active = !!st && ACTIVE.includes(st.phase)
  const from = useRef('')
  if (st && !from.current) from.current = st.current
  useEffect(() => {
    if (!active) return
    const begun = Date.now()
    let live = true
    let timer = 0
    const look = async () => {
      try {
        const now = await getUpdate(http)
        if (!live) return
        if (now.current !== from.current) { location.reload(); return }
        set(now)
      } catch {
        // It can't be reached while it restarts.
        if (live) set((s) => s && { ...s, phase: 'restarting' })
      }
      if (!live) return
      setSlow(Date.now() - begun > SLOW_MS)
      timer = window.setTimeout(() => void look(), POLL_MS)
    }
    timer = window.setTimeout(() => void look(), POLL_MS)
    return () => { live = false; window.clearTimeout(timer) }
  }, [active, http, set])
  const fetching = st?.installer?.phase === 'downloading' || st?.installer?.phase === 'verifying'
  useEffect(() => {
    if (!fetching) return
    const timer = window.setInterval(() => { if (document.visibilityState === 'visible') reload() }, POLL_MS)
    return () => window.clearInterval(timer)
  }, [fetching, reload])

  if (!st) return <><PageHead title={title} />{failed ? <LoadFailed what={title} why={why(failed)} retry={reload} /> : <Spinner />}</>

  const check = async () => {
    setChecking(true)
    try {
      const now = await checkForUpdate(http)
      set(now)
      if (!now.checkError && !now.latest) toast(t('You have the newest version'))
    } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setChecking(false) }
  }
  const start = async (call: typeof applyUpdate) => {
    setAsking(true)
    try { set(await call(http)) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setAsking(false) }
  }
  const l = st.latest
  const install = async () => {
    const before = st.beforeUpdate
    const body = <>{t('The server restarts, which pauses anything playing for a moment. Your library and settings are kept.')}{before && <><br />{tx(before.message)}<br />{before.modules.map((m) => tx(m.line)).join(' · ')}</>}</>
    if (l && await ask({ title: t('Install WittyMediaServer {version}?', { version: l.version }), body, confirm: before ? tx(before.button) : t('Install and restart') })) await start(applyUpdate)
  }
  // The download this copy needs: the package it replaces itself from, or its installer.
  const size = st.method === 'installer' ? st.installer?.size : st.method === 'apply' ? l?.size : 0
  const idleInstaller = !st.installer || st.installer.phase === 'idle'
  return (
    <>
      <PageHead title={title} desc={t('New versions of WittyMediaServer are published on GitHub. Each one is signed, and this server installs only releases whose signature and checksum it can verify.')} />
      <Section>
        <Row label={<>{t('Installed version')}: <b>{st.current}</b></>} desc={st.checkedAt ? t('Last checked {time}', { time: date(st.checkedAt, { dateStyle: 'medium', timeStyle: 'short' }) }) : t('Not checked yet')}>
          <Button size="sm" busy={checking} disabled={checking || active} onClick={() => void check()}>{checking ? t('Checking…') : t('Check now')}</Button>
        </Row>
        <div className="app-upd-status" role="status">
          {st.withdrawn && <div className="warn-box">{t('This version was withdrawn by the project: {reason}. Update as soon as a newer one is offered.', { reason: st.withdrawn })}</div>}
          {st.checkError && <div className="error">{t('The last check didn’t work: {error}', { error: st.checkError })}</div>}
          {!l && !st.checkError && st.checkedAt && <p className="muted">{t('You have the newest version.')}</p>}
          <Progress st={st} slow={slow} />
        </div>
      </Section>
      {l && (
        <Section title={t('Newest version')} desc={[l.title, t('Version {version}', { version: l.version }), l.prerelease ? t('pre-release') : '', l.publishedAt ? date(l.publishedAt, { dateStyle: 'medium' }) : '', size ? fileSize(size) : ''].filter(Boolean).map(bidi).join(' · ')}>
          <div className="app-pad app-upd-new">
            {st.method !== 'apply' && st.reason && <p>{tx(st.reason)}</p>}
            {st.beforeUpdate && <Before before={st.beforeUpdate} />}
            {st.method === 'apply' && !active && <div><Button variant="primary" busy={asking} onClick={() => void install()}>{st.phase === 'failed' ? t('Try again') : t('Update now')}</Button></div>}
            {st.method === 'installer' && idleInstaller && <div><Button variant="primary" icon={<IconDownload />} busy={asking} onClick={() => void start(fetchUpdateInstaller)}>{t('Download the installer')}</Button></div>}
            {st.method === 'installer' && st.installer && <Installer st={st} installer={st.installer} busy={asking} retry={() => void start(fetchUpdateInstaller)} />}
            {st.method === 'docker' && <Docker image={st.image ?? 'ghcr.io/wittywilla/wittymediaserver:alpha'} />}
            <WhatsNew changes={l.changes} />
            <p><WebLink href={l.url || st.page}>{t('Release page on GitHub ›')}</WebLink></p>
          </div>
        </Section>
      )}
      <Automatic />
    </>
  )
}

function Automatic() {
  const { http } = useSession()
  const { value, set } = useReload(() => getSettings(http))
  if (!value) return null
  const save = async (updateCheck: boolean) => {
    set({ ...value, updateCheck })
    try { await changeSettings(http, { updateCheck }) } catch (e) { set(value); toast(why(e), { tone: 'danger' }) }
  }
  return (
    <Section title={t('Automatic checks')}>
      <Row label={t('Check for updates automatically')} desc={t('Twice a day the server asks GitHub for its list of releases. Nothing about you or your library is sent, and nothing installs without you.')}>
        <Switch label={t('Check for updates automatically')} checked={value.updateCheck} onChange={(v) => void save(v)} />
      </Row>
    </Section>
  )
}

const part = (done: number, total: number) => (total > 0 ? Math.min(100, (done / total) * 100) : undefined)

function Progress({ st, slow }: { st: UpdateStatus; slow: boolean }) {
  switch (st.phase) {
    case 'downloading': {
      const words = st.total ? t('Downloading… {done} of {total}', { done: fileSize(st.done), total: fileSize(st.total) }) : t('Downloading… {done}', { done: fileSize(st.done) })
      return <><p>{words}</p><Bar value={part(st.done, st.total)} label={t('Downloading')} /></>
    }
    case 'verifying': return <p>{t('Checking the signature and checksum…')}</p>
    case 'installing': return <p>{t('Installing the new files…')}</p>
    case 'restarting': return <p>{slow ? t('The server hasn’t come back yet. If it doesn’t, start WittyMediaServer again (tray icon or Start menu); the new version is installed.') : t('Restarting… this page reloads by itself when the new version is running.')}</p>
    case 'failed': return <div className="error">{t('The update didn’t install, and the server keeps running the version it has: {error}', { error: st.error ?? '' })}</div>
    default: return null
  }
}

// The modules the newer server turns off until they're updated, and whether each update is ready.
function Before({ before }: { before: BeforeUpdate }) {
  return (
    <div className={before.allReady ? 'set-prose' : 'warn-box'}>
      <h3>{tx(before.title)}</h3>
      <p>{tx(before.message)}</p>
      <ul>{before.modules.map((m) => <li key={m.id}>{tx(m.line)}</li>)}</ul>
    </div>
  )
}

function Installer({ st, installer: d, busy, retry }: { st: UpdateStatus; installer: UpdateInstaller; busy: boolean; retry: () => void }) {
  const windows = d.name.endsWith('.msi'), mac = d.name.includes('-macos-')
  if (d.phase === 'downloading' || d.phase === 'verifying') {
    return (
      <div role="status">
        <p>{d.phase === 'verifying' ? t('Checking it against the release’s signed checksums…') : t('Downloading {name}… {done} of {total}', { name: d.name, done: fileSize(d.done), total: fileSize(d.size) })}</p>
        <Bar value={part(d.done, d.size)} label={t('Downloading')} />
      </div>
    )
  }
  if (d.phase === 'failed') return <><div className="error" role="alert">{t('The installer didn’t download, and nothing was kept: {error}', { error: d.error ?? '' })}</div><div><Button busy={busy} onClick={retry}>{t('Try again')}</Button></div></>
  if (d.phase !== 'ready') return <p className="muted">{t('The installer for this computer is')} <code>{d.name}</code>. {t('It’s checked against the release’s signed checksums before it’s kept.')}</p>
  return (
    <div className="set-prose">
      <p role="status"><b>{t('Downloaded and checked.')}</b> <code>{d.name}</code> {t('matches the release’s signed checksum.')}</p>
      <ol>
        {d.command && <li>{t('On the server’s computer, as its administrator, run:')}<Command text={d.command} /></li>}
        <li>{d.command ? t('Or save it on this device:') : t('Save it on this device:')} <a className="btn sm" href={BASE + '/update/installer'} download={d.name}><IconDownload /> {t('Save the installer')}</a></li>
        {!d.command && <li>{windows ? t('On the server’s computer, open the installer.') : mac ? t('On the Mac, open the installer.') : t('On the server’s computer, unpack it over the old copy.')}</li>}
        <li>{windows ? t('The installer updates in place: it stops the server, puts the new version in, and starts it again. Your libraries, settings and watch history are kept.') : t('Your libraries, settings and watch history are kept.')} {t('This page shows the new version once it’s running, instead of {version}.', { version: st.current })}</li>
      </ol>
      {windows && <p>{t('The installer isn’t code-signed yet, so Windows may say it doesn’t recognise it: choose')} <b>{t('More info')}</b>{t(', then')} <b>{t('Run anyway')}</b>. {t('On a PC with Smart App Control on, Windows blocks installers that aren’t signed; signed releases are on the way.')}</p>}
    </div>
  )
}

function Docker({ image }: { image: string }) {
  return (
    <div className="set-prose">
      <p>{t('With Docker Compose, in the folder with your')} <code>docker-compose.yml</code>:</p>
      <Command text={'docker compose pull\ndocker compose up -d'} />
      <p>{t('With')} <code>docker run</code>{t(': pull the image, then remove and recreate the container with the same command you started it with.')}</p>
      <Command text={`docker pull ${image}\ndocker rm -f wittymediaserver`} />
      <p>{t('Your')} <code>/config</code> {t('volume stays, with your libraries, settings and watch history.')}</p>
    </div>
  )
}

function Command({ text }: { text: string }) {
  const box = useRef<HTMLElement>(null)
  // A server at home usually isn't on a secure page, where the clipboard can't be written: the text is selected instead.
  const copy = async () => {
    try { await navigator.clipboard.writeText(text); toast(t('Copied')) } catch {
      if (box.current) getSelection()?.selectAllChildren(box.current)
      toast(t('Select the text and copy it'))
    }
  }
  return (
    <div className="help-code app-upd-command">
      <pre tabIndex={0} role="group" aria-label={t('Command')}><code ref={box}>{text}</code></pre>
      <button type="button" className="btn sm ghost help-copy" onClick={() => void copy()} aria-label={t('Copy this')}><IconCopy size={16} /><span>{t('Copy')}</span></button>
    </div>
  )
}

function WhatsNew({ changes }: { changes: UpdateChange[] }) {
  if (!changes.length) return null
  return (
    <div className="app-upd-whatsnew">
      <h3>{changes.length > 1 ? t('What’s new in the {count} versions since yours', { count: changes.length }) : t('What’s new')}</h3>
      {changes.map((c, i) => (
        <details key={c.version} open={i === 0} className="app-upd-version">
          <summary>{t('Version {version}', { version: c.version })}</summary>
          <Suspense fallback={<Spinner />}><Notes version={c.version} text={c.notes} /></Suspense>
        </details>
      ))}
    </div>
  )
}
