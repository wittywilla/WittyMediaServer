// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState, type ReactNode } from 'react'
import '../../help/help.css'
import './lists.css'
import { CodeBlock, GuideBody } from '../../help/GuideBody'
import { parse } from '../../help/markdown'
import { date, t, tx } from '../../i18n'
import { fileSizeText } from '../../sizeText'
import { WebLink } from '../../components/WebLink'
import { Button } from '../../ui/Button'
import { Select, Switch } from '../../ui/Field'
import { Notice } from '../../ui/Notice'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { applyUpdate, changeSettings, checkForUpdate, fetchUpdateInstaller, getSettings, getUpdate, getUpdateInstallerPath, setUpdateChannel, type UpdateInstaller, type UpdateRelease, type UpdateStatus } from '../api/client.generated'
import { BASE } from '../api/http'
import { useReload } from '../forms'
import { Restarting, useInstance, useWhile } from '../restart'
import { saveFile } from '../screens/files'
import { useSession } from '../session'
import { Bar, LoadFailed, PageHead, Row, Section, Spinner } from '../ui/parts'
import { newer } from '../updates'
import { why } from '../words'
import type { Channel } from './modules/channelModel.ts'
import { percent } from './backupModel'
import { channelName } from './modules/Channels'
import { CHANNEL_ORDER, channelWords } from './modules/channelWords.ts'
import { linked } from '../../ui/linked'

// The server's own updates: which version runs, whether a newer one is out, and how this copy gets it: by itself, with an
// installer, or as a new container.

export function Updates() {
  const { http } = useSession()
  const { value: status, failed, reload, set } = useReload(() => getUpdate(http))
  const settings = useReload(() => getSettings(http))
  const instance = useInstance()
  const [busy, setBusy] = useState('')
  const moving = status?.phase === 'downloading' || status?.phase === 'verifying' || status?.phase === 'installing'
  const fetching = status?.installer?.phase === 'downloading' || status?.installer?.phase === 'verifying'
  // An update sends no events, so it is asked after while it goes on.
  useWhile(moving || fetching, 2000, reload)
  // It may start again between two looks: then it doesn't answer.
  const away = moving && !!failed
  if (!status) return failed ? <LoadFailed what={t('Updates')} why={why(failed)} retry={reload} /> : <Spinner />

  const act = async (what: string, run: () => Promise<UpdateStatus>) => {
    setBusy(what)
    try { set(await run()) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy('') }
  }
  const latest = newer(status)
  const apply = async () => {
    if (!latest) return
    const before = status.beforeUpdate
    const body = <>{t('The server starts again, which stops anything playing for a moment. Your libraries, settings and watch history are kept. Going back to the version you have now isn’t offered here, so make a backup first if you may want to.')}{before && <> {tx(before.message)}</>}</>
    if (await ask({ title: t('Install WittyMediaServer {version}?', { version: latest.version }), body, confirm: t('Install and restart') })) await act('apply', () => applyUpdate(http))
  }
  const auto = async (updateCheck: boolean) => {
    try { settings.set(await changeSettings(http, { updateCheck })); toast(t('Saved')) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  const working = moving || status.phase === 'restarting'
  return (
    <>
      <PageHead title={t('Updates')} desc={t('New versions of the server itself.')} />
      <Section>
        {status.withdrawn && <Notice tone="danger" title={t('This version was withdrawn')}>{status.withdrawn}</Notice>}
        <Row label={t('Version {version}', { version: status.current })} desc={<span role="status">{
          status.checkError ? t('The last check didn’t work: {why}', { why: status.checkError })
            : latest ? t('Version {version} is available.', { version: latest.version })
            : status.checkedAt ? t('You have the newest version') : t('Not checked yet')
        }{status.checkedAt && ' · ' + t('Last checked {time}', { time: date(status.checkedAt, { dateStyle: 'medium', timeStyle: 'short' }) })}</span>}>
          <Button busy={busy === 'check'} disabled={working} onClick={() => void act('check', () => checkForUpdate(http))}>{t('Check now')}</Button>
        </Row>
        <Row label={t('Release channel')} desc={status.channelChosen ? t('Which releases the server is offered. Choosing one installs nothing: the next check looks there.') : t('Following the channel of the version you have, {channel}. Choosing one installs nothing: the next check looks there.', { channel: channelName(status.channel as Channel) })}>
          <Select aria-label={t('Release channel')} value={status.channelChosen ? status.channel : ''} disabled={working || busy === 'channel'}
            onChange={(e) => void act('channel', () => setUpdateChannel(http, e.target.value ? { channel: e.target.value } : {}))}
            options={[{ value: '', label: t('Same as this version') }, ...CHANNEL_ORDER.map((c) => ({ value: c, label: channelName(c) }))]} />
        </Row>
        {status.channel !== 'stable' && <Notice tone="warn" title={channelName(status.channel as Channel)}>{status.channel === 'alpha' /* its own sentence asks for backups: said once, with why */
          ? t('A steadier nightly, released at set milestones. Make a backup before each update: you can’t go back to an older version without one.')
          : <>{channelWords(status.channel as Channel)}{(status.channel === 'testing' || status.channel === 'nightly') && ' ' + t('Make a backup before installing one: going back isn’t offered.')}</>}</Notice>}
        {settings.value && <Row label={t('Look for new versions')} desc={t('Twice a day the server asks GitHub whether there’s a newer one. It never installs one by itself.')}>
          <Switch label={t('Look for new versions')} checked={settings.value.updateCheck} onChange={(v) => void auto(v)} />
        </Row>}
      </Section>
      {status.phase === 'restarting' || away
        ? <Section title={t('Installing')}><Restarting before={instance} to="/settings/updates" words={t('The new version is in place, and the server is starting it.')} /></Section>
        : moving && <Section title={t('Installing')}><Going status={status} /></Section>}
      {status.phase === 'failed' && <Notice tone="danger" title={t('The update didn’t install')} action={status.canApply && latest && <Button busy={busy === 'apply'} onClick={() => void apply()}>{t('Try again')}</Button>}>{t('The server keeps running the version it has.')} {status.error}</Notice>}
      {latest && !working && (
        <Section title={latest.title || t('Version {version}', { version: latest.version })} desc={<Facts release={latest} size={status.method === 'installer' ? status.installer?.size : status.method === 'apply' ? latest.size : undefined} />}
          actions={status.canApply && status.method === 'apply' && status.phase !== 'failed' && <Button variant="primary" busy={busy === 'apply'} onClick={() => void apply()}>{t('Install and restart')}</Button>}>
          {status.beforeUpdate && <div className="set-prose">
            <h3>{tx(status.beforeUpdate.title)}</h3>
            <p>{tx(status.beforeUpdate.message)}</p>
            <ul>{status.beforeUpdate.modules.map((m) => <li key={m.id}>{tx(m.line)}</li>)}</ul>
          </div>}
          {status.reason && !status.canApply && <p className="set-prose">{tx(status.reason)}</p>}
          {status.method === 'installer' && status.installer && <Installer installer={status.installer} busy={busy === 'installer'} fetch={() => void act('installer', () => fetchUpdateInstaller(http))} />}
          {status.method === 'docker' && <Docker image={status.image} />}
          <WhatsNew release={latest} />
          <p className="app-pad"><WebLink href={latest.url || status.page}>{t('Release page on GitHub')}<span className="sr-only"> {t('(opens in a new tab)')}</span></WebLink></p>
        </Section>
      )}
    </>
  )
}

function Facts({ release, size }: { release: UpdateRelease; size?: number }) {
  return <>{[
    t('Version {version}', { version: release.version }),
    release.prerelease && t('pre-release'),
    release.publishedAt && date(release.publishedAt, { dateStyle: 'medium' }),
    size && fileSizeText(size),
  ].filter(Boolean).join(' · ')}</>
}

function Progress({ words, done, total }: { words: string; done: number; total: number }) {
  return (
    <div className="app-pad">
      <p role="status">{words}</p>
      <Bar value={percent(done, total)} label={words} />
      {total > 0 && <p className="muted">{t('{done} of {total}', { done: fileSizeText(done), total: fileSizeText(total) })}</p>}
    </div>
  )
}

function Going({ status }: { status: UpdateStatus }) {
  if (status.phase === 'downloading') return <Progress words={t('Downloading the new version')} done={status.done} total={status.total} />
  return <Progress words={status.phase === 'verifying' ? t('Checking the signature and checksum…') : t('Installing the new files…')} done={0} total={0} />
}

/** For a copy that can't replace its own files: the server fetches and checks the installer, and a person runs it. */
function Installer({ installer, busy, fetch }: { installer: UpdateInstaller; busy: boolean; fetch: () => void }) {
  const name = <code>{installer.name}</code>
  let shown: ReactNode
  switch (installer.phase) {
    case 'downloading': return <Progress words={t('Downloading the installer')} done={installer.done} total={installer.size} />
    case 'verifying': return <Progress words={t('Checking it against the release’s signed checksums…')} done={0} total={0} />
    case 'failed': return <Notice tone="danger" title={t('The installer didn’t download, and nothing was kept')} action={<Button busy={busy} onClick={fetch}>{t('Try again')}</Button>}>{installer.error}</Notice>
    case 'ready':
      shown = <>
        <p role="status"><b>{t('Downloaded and checked.')}</b> {name}</p>
        {installer.command
          ? <><p>{t('On the server’s computer, as its administrator, run:')}</p><CodeBlock v={installer.command} /></>
          : <p>{t('Save it, then open it on the server’s computer. It puts the new version in place of this one.')}</p>}
        <p>{t('Your libraries, settings and watch history are kept.')}</p>
        <Button onClick={() => saveFile(BASE + getUpdateInstallerPath(), installer.name)}>{t('Save the installer')}</Button>
      </>
      break
    default:
      shown = <>
        <p>{linked(t('The installer for this computer is {name}.'), { name })} {t('It’s checked against the release’s signed checksums before it’s kept.')}</p>
        <Button variant="primary" busy={busy} onClick={fetch}>{t('Download the installer')}</Button>
      </>
  }
  return <div className="set-prose">{shown}</div>
}

/** A container is replaced, not updated: its new image is pulled, and it is made again. */
function Docker({ image }: { image?: string }) {
  return (
    <div className="set-prose">
      <h3>{t('With Docker Compose')}</h3>
      <p>{t('In the folder with your compose file:')}</p>
      <CodeBlock v={'docker compose pull\ndocker compose up -d'} />
      {image && <>
        <h3>{t('With docker run')}</h3>
        <p>{t('Pull the image, remove the container, then make it again with the command you first used.')}</p>
        <CodeBlock v={`docker pull ${image}\ndocker rm -f wittymediaserver`} />
      </>}
      <p>{t('Your /config volume stays, with your libraries, settings and watch history.')}</p>
    </div>
  )
}

/** The release's own notes, drawn by the guides' reader: nothing in them can act as HTML. */
function WhatsNew({ release }: { release: UpdateRelease }) {
  // Every version since the one running, when the releases say; else the newest one's notes.
  const changes = release.changes.filter((c) => c.notes.trim())
  if (!changes.length && !release.notes.trim()) return null
  return (
    <details className="lic-group">
      <summary>{t('What’s new')}</summary>
      {changes.length > 0 ? changes.map((c, i) => (
        <section key={c.version}>
          <h3>{t('Version {version}', { version: c.version })}</h3>
          <div className="help-prose" dir="auto"><GuideBody blocks={parse(c.notes)} signedIn idPrefix={`new-${i}-`} shift={3} /></div>
        </section>
      )) : <div className="help-prose" dir="auto"><GuideBody blocks={parse(release.notes)} signedIn idPrefix="new-" shift={2} /></div>}
    </details>
  )
}
