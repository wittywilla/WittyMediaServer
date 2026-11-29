// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useMemo, useRef, useState } from 'react'
import { useLocation, useNavigate } from 'react-router-dom'
import { api, downloadFile, fmtDateTime } from '../../api'
import { forgetUpdateStatus, loadUpdateStatus, type BeforeUpdate, type Installer, type UpdateInfo, type UpdateStatus } from '../../components/UpdateBanner'
import { WebLink } from '../../components/WebLink'
import { copyText, GuideBody } from '../../help/GuideBody'
import { parse, type Block } from '../../help/markdown'
import '../../help/help.css'
import { IconCopy, IconDownload } from '../../icons'
import { toast, useApp } from '../../state'
import { ask } from '../../ui/Overlay'
import SpecPage from '../../spec/SpecPage'
import { NEWEST, updatesSpec, type UpdatesView } from '../../spec/specs/updates'
import { date, t, bidi, tx } from '../../i18n'

// Updates: what is installed, what GitHub has, what changed since, and the one way this copy
// updates. A copy that can replace its own files does it with one click: the server verifies the
// release's signature and checksum, swaps the program's files (never the data) and restarts. A copy
// a package or Windows installer owns gets that installer, checked the same way, for the admin to
// run. A container gets the commands that pull the new image.

const ACTIVE = ['downloading', 'verifying', 'installing', 'restarting']
const mb = (n = 0) => (n / 1048576).toFixed(n < 10485760 ? 1 : 0)

export function Updates() {
  const { setUpdate } = useApp()
  const loc = useLocation()
  const nav = useNavigate()
  const [st, setSt] = useState<UpdateStatus | null>(null)
  const [auto, setAuto] = useState(true)
  const [checking, setChecking] = useState(false)
  const [slow, setSlow] = useState(false) // the server has not come back yet
  const from = useRef('')
  const started = useRef(false)
  const show = (n: UpdateStatus) => { setSt(n); setUpdate(n.latest?.version || '') }
  useEffect(() => {
    loadUpdateStatus(true).then(show).catch((e) => toast(e.message))
    api.get<Record<string, string>>('/settings').then((s) => setAuto(s.updateCheck !== '0')).catch(() => {})
  }, [])

  // While installing: follow the progress, then wait for the new version.
  const active = !!st && ACTIVE.includes(st.phase)
  useEffect(() => {
    if (!active || !st) return
    if (!from.current) from.current = st.current
    const begun = Date.now()
    const timer = setInterval(async () => {
      try {
        const n = await api.get<UpdateStatus>('/update')
        if (n.current !== from.current) { window.location.reload(); return } // the new version is running
        setSt(n)
      } catch {
        setSt((s) => s && { ...s, phase: 'restarting' }) // unreachable while it restarts
      }
      setSlow(Date.now() - begun > 3 * 60_000)
    }, 1000)
    return () => clearInterval(timer)
  }, [active])

  // While the installer downloads: follow it.
  const fetching = st?.installer?.phase === 'downloading' || st?.installer?.phase === 'verifying'
  useEffect(() => {
    if (!fetching) return
    const timer = setInterval(() => { api.get<UpdateStatus>('/update').then(setSt).catch(() => {}) }, 1000)
    return () => clearInterval(timer)
  }, [fetching])

  const check = async () => {
    setChecking(true)
    try {
      const n = await api.post<UpdateStatus>('/update/check')
      show(n)
      forgetUpdateStatus()
      if (n.checkError) toast(n.checkError)
      else if (!n.latest) toast(t('You have the newest version'))
    } catch (e: any) { toast(e.message) } finally { setChecking(false) }
  }
  const apply = async () => {
    const before = st?.beforeYouUpdate
    const body = t('The server restarts, which pauses anything playing for a moment. Your library and settings are kept.') + (before ? ` ${tx(before.message)} ${before.modules.map((m) => tx(m.line)).join(' · ')}` : '')
    if (!st?.latest || !await ask({ title: t('Install WittyMediaServer {version}?', { version: st.latest.version }), body, confirm: before ? tx(before.button) : t('Install and restart') })) return
    try { from.current = st.current; setSt(await api.post<UpdateStatus>('/update/apply')) } catch (e: any) { toast(e.message) }
  }
  const fetchInstaller = async () => {
    try { setSt(await api.post<UpdateStatus>('/update/installer')) } catch (e: any) { toast(e.message) }
  }
  const setAutoCheck = async (v: boolean) => {
    setAuto(v)
    try { await api.put('/settings', { updateCheck: v ? '1' : '0' }) } catch (e: any) { setAuto(!v); toast(e.message) }
  }

  // Update from the banner: start the one way this copy updates, once it's known.
  useEffect(() => {
    if (!st?.latest || started.current || !(loc.state as { startUpdate?: boolean } | null)?.startUpdate) return
    started.current = true
    nav(loc.pathname + loc.hash, { replace: true, state: null })
    if (st.method === 'apply' && !active) apply()
    else if (st.method === 'installer' && !st.installer?.phase) fetchInstaller()
  }, [st, loc.state])

  const l = st?.latest
  // The download this copy needs: the package it replaces itself from, or its installer.
  const size = st?.method === 'installer' ? st.installer?.size : st?.method === 'apply' ? l?.size : 0
  const view: UpdatesView = {
    current: st?.current || '', checkedAt: st?.checkedAt ? fmtDateTime(st.checkedAt) : '', withdrawn: st?.withdrawn || '', checkError: st?.checkError || '',
    upToDate: !!st && !l && !st.checkError && !!st.checkedAt,
    latest: l ? { title: l.title || '', version: l.version, meta: [t('Version {version}', { version: l.version }), l.prerelease ? t('pre-release') : '', l.published ? date(l.published, { dateStyle: 'short' }) : '', size ? t('{size} MB', { size: mb(size) }) : ''].filter(Boolean).map(bidi).join(' · ') } : null,
    method: st?.method || '', hasInstallerPhase: !!st?.installer?.phase, active, checking, auto,
  }
  const page = updatesSpec(view)
  const newAt = page.sections.findIndex((x) => x.h === t(NEWEST))
  const onAction = (id: string) => { if (id === 'check') check(); else if (id === 'apply') apply(); else if (id === 'installer') fetchInstaller() }
  const onField = (id: string, v: string | number | boolean | File) => { if (id === 'auto') setAutoCheck(!!v) }
  const progress = st && st.phase !== 'idle' && (
    <div className={'upd-progress' + (st.phase === 'failed' ? ' failed' : '')} role="status" aria-live="polite">
      {st.phase === 'downloading' && <>
        <span>{st.total ? t('Downloading… {done} of {total} MB', { done: mb(st.done), total: mb(st.total) }) : t('Downloading… {done} MB', { done: mb(st.done) })}</span>
        <progress max={st.total || undefined} value={st.total ? st.done || 0 : undefined} />
      </>}
      {st.phase === 'verifying' && <span>{t('Checking the signature and checksum…')}</span>}
      {st.phase === 'installing' && <span>{t('Installing the new files…')}</span>}
      {st.phase === 'restarting' && <span>{slow
        ? t('The server hasn’t come back yet. If it doesn’t, start WittyMediaServer again (tray icon or Start menu); the new version is installed.')
        : t('Restarting… this page reloads by itself when the new version is running.')}</span>}
      {st.phase === 'failed' && <span>{t('The update didn’t install, and the server keeps running the version it has: {error}', { error: st.error || '' })}</span>}
    </div>
  )
  return (
    <SpecPage embedded page={page} handled={new Set(['check', 'apply', 'installer'])} onAction={onAction} onField={onField}
      after={{
        0: progress || undefined,
        ...(newAt >= 0 && st && l ? { [newAt]: (
          <div className="upd-new">
            {st.method !== 'apply' && st.reason && <p className="upd-msg">{tx(st.reason)}</p>}
            {st.method === 'installer' && st.installer && <InstallerSteps st={st} installer={st.installer} retry={fetchInstaller} />}
            {st.method === 'docker' && <DockerSteps image={st.image || 'ghcr.io/wittywilla/wittymediaserver:alpha'} />}
            {st.beforeYouUpdate && <BeforeYouUpdate before={st.beforeYouUpdate} />}
            <WhatsNew info={l} />
            <WebLink href={l.url || st.page}>{t('Release page on GitHub ›')}</WebLink>
          </div>
        ) } : {}),
      }} />
  )
}

// The modules the newer server turns off until they're updated, and whether each update is ready:
// the one place an admin learns of a missing module before it's too late.
function BeforeYouUpdate({ before }: { before: BeforeUpdate }) {
  return (
    <section className="upd-before" aria-labelledby="upd-before-h">
      <h3 id="upd-before-h">{tx(before.title)}</h3>
      <p>{tx(before.message)}</p>
      <ul>{before.modules.map((m) => <li key={m.id} className={m.ready ? '' : 'warn'}>{tx(m.line)}</li>)}</ul>
    </section>
  )
}

// The installer, from asking for it to running it.
function InstallerSteps({ st, installer: d, retry }: { st: UpdateStatus; installer: Installer; retry: () => void }) {
  const [saving, setSaving] = useState(false)
  const windows = d.name.endsWith('.msi'), mac = d.name.includes('-macos-')
  const save = async () => {
    setSaving(true)
    try { await downloadFile('/update/installer', d.name) } catch (e: any) { toast(e.message) } finally { setSaving(false) }
  }
  if (d.phase === 'downloading' || d.phase === 'verifying') {
    return (
      <div className="upd-progress" role="status" aria-live="polite">
        <span>{d.phase === 'verifying' ? t('Checking it against the release’s signed checksums…')
          : d.size ? t('Downloading {name}… {done} of {total} MB', { name: d.name, done: mb(d.done), total: mb(d.size) }) : t('Downloading {name}… {done} MB', { name: d.name, done: mb(d.done) })}</span>
        <progress max={d.size || undefined} value={d.size ? d.done || 0 : undefined} />
      </div>
    )
  }
  if (d.phase === 'failed') {
    return (
      <div className="upd-progress failed" role="alert">
        <span>{t('The installer didn’t download, and nothing was kept: {error}', { error: d.error || '' })}</span>
        <div><button className="btn sm" onClick={retry}>{t('Try again')}</button></div>
      </div>
    )
  }
  if (d.phase !== 'ready') return <p className="upd-msg">{t('The installer for this computer is')} <code>{d.name}</code>{d.size ? ' ' + t('({size} MB)', { size: mb(d.size) }) : ''}. {t('It’s checked against the release’s signed checksums before it’s kept.')}</p>
  return (
    <div className="upd-steps">
      <p className="upd-ok" role="status"><b>{t('Downloaded and checked.')}</b> <code>{d.name}</code> {t('matches the release’s signed checksum.')}</p>
      <ol>
        {d.command
          ? <li>{t('On the server’s computer, as its administrator, run:')}<Command text={d.command} /></li>
          : <li>{windows ? t('On the server’s computer, open the installer.') : mac ? t('On the Mac, open the installer.') : t('On the server’s computer, unpack it over the old copy.')} {t('It’s saved there as:')}<Command text={d.path || d.name} label={t('Where it is')} /></li>}
        <li>{t('Or save it on this device:')} <button className="btn sm" onClick={save} disabled={saving}><IconDownload /> {saving ? t('Saving…') : t('Save the installer')}</button></li>
        <li>{windows ? t('The installer updates in place: it stops the server, puts the new version in, and starts it again. Your libraries, settings and watch history are kept.') : t('Your libraries, settings and watch history are kept.')} {st.current ? t('This page shows the new version once it’s running, instead of {version}.', { version: st.current }) : t('This page shows the new version once it’s running.')}</li>
      </ol>
      {windows && <p className="upd-msg">{t('The installer isn’t code-signed yet, so Windows may say it doesn’t recognise it: choose')} <b>{t('More info')}</b>{t(', then')} <b>{t('Run anyway')}</b>. {t('On a PC with Smart App Control on, Windows blocks installers that aren’t signed; signed releases are on the way.')}</p>}
    </div>
  )
}

// A container's way: pull the new image, then recreate the container. The words match the install
// guide's.
function DockerSteps({ image }: { image: string }) {
  return (
    <div className="upd-steps">
      <p>{t('With Docker Compose, in the folder with your')} <code>docker-compose.yml</code>:</p>
      <Command text={'docker compose pull\ndocker compose up -d'} />
      <p>{t('With')} <code>docker run</code>{t(': pull the image, then remove and recreate the container with the same command you started it with.')}</p>
      <Command text={`docker pull ${image}\ndocker rm -f wittymediaserver`} />
      <p className="upd-msg">{t('Your')} <code>/config</code> {t('volume stays, with your libraries, settings and watch history.')}</p>
    </div>
  )
}

function Command({ text, label }: { text: string; label?: string }) {
  const [copied, setCopied] = useState(false)
  const copy = async () => {
    if (!await copyText(text)) { toast(t('Select the text and copy it')); return }
    setCopied(true)
    setTimeout(() => setCopied(false), 1800)
  }
  return (
    <div className="help-code upd-command">
      <pre tabIndex={0} role="group" aria-label={label || t('Command')}><code>{text}</code></pre>
      <button type="button" className="btn sm ghost help-copy" onClick={copy} aria-label={copied ? t('Copied') : t('Copy this')}><IconCopy size={16} /><span>{copied ? t('Copied') : t('Copy')}</span></button>
    </div>
  )
}

// What changed in every version since this one, newest first, drawn by the help pages' Markdown
// reader: nothing from the notes can act as HTML, and links open outside the app.
function WhatsNew({ info }: { info: UpdateInfo }) {
  const { user } = useApp()
  // Only what changed: a release's own notes are the page on GitHub, with its table of downloads.
  const changes = useMemo(() => (info.changes || []).map((c) => ({ ...c, blocks: parse(c.notes) as Block[] })), [info])
  if (!changes.length) return null
  return (
    <div className="upd-whatsnew">
      <h3 className="upd-whatsnew-title">{changes.length > 1 ? t('What’s new in the {count} versions since yours', { count: changes.length }) : t('What’s new')}</h3>
      {changes.map((c, i) => (
        <details key={c.version} open={i === 0} className="upd-version">
          <summary>{t('Version {version}', { version: c.version })}</summary>
          <div className="help-prose upd-notes"><GuideBody blocks={c.blocks} signedIn={!!user} idPrefix={`v${c.version.replace(/\W/g, '-')}-`} shift={1} /></div>
        </details>
      ))}
    </div>
  )
}
