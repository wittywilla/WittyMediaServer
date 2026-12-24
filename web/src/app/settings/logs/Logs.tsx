// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useCallback, useEffect, useState } from 'react'
import { useNavigate, useSearchParams } from 'react-router-dom'
import '../../shared/settings/logs/logs.css'
import { date, num, t, tn } from '../../../i18n'
import { IconCheck } from '../../../icons'
import { Button, LinkButton } from '../../../ui/Button'
import { Tabs } from '../../../ui/Choice'
import { Field, Input } from '../../../ui/Field'
import { Notice } from '../../../ui/Notice'
import { Dialog } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import { changeLogSettings, getCrashPath, getLogSettings, LIMITS, markCrashSeen, saveLogEvidence, type Crash, type LogHealth, type LogSettings, type LogSettingsChange } from '../../api/client.generated'
import { BASE } from '../../api/http'
import { useFormState, useReload } from '../../forms'
import { saveFile } from '../../screens/files'
import { useSession } from '../../session'
import { LoadFailed, PageHead, Spinner } from '../../ui/parts'
import { why } from '../../words'
import { Bundle } from './Bundle'
import { Crashes } from './Crashes'
import { Files } from './Files'
import { Levels } from './Levels'
import { crashLink, inTrouble, tabLink, tabOf, TABS, unseen, type Tab } from './model'
import { Modules } from './Modules'
import { Viewer } from './Viewer'
import { moment } from './words'

// The server's log: reading it, how much is written, the files, the crash reports, and one file of it all for whoever
// helps. The address says which tab, session or module, so a link can go straight to one.

/** What each tab is given: the settings as they are, and how to change them. */
export type Page = {
  view: LogSettings
  /** Saves a change, says `said` when it's kept and why when it isn't. True when it was kept. */
  change: (body: LogSettingsChange, said?: string) => Promise<boolean>
  busy: boolean
  reload: () => void
}

const tabName = (tab: Tab): string => {
  switch (tab) {
    case 'viewer': return t('Viewer')
    case 'levels': return t('What to log')
    case 'modules': return t('Modules')
    case 'files': return t('Files')
    case 'crashes': return t('Crash reports')
    case 'bundle': return t('Download logs')
  }
}

export default function Logs() {
  const { http } = useSession()
  const [params] = useSearchParams()
  const tab = tabOf(params)
  const { value: view, failed, reload, set } = useReload(() => getLogSettings(http))
  // The viewer hears about the log's own trouble with every answer.
  const [heard, setHeard] = useState<LogHealth | null>(null)
  const [busy, setBusy] = useState(false)
  const [saving, setSaving] = useState(false)
  useEffect(() => { if (view) setHeard(view.health) }, [view])
  const onHealth = useCallback((h: LogHealth) => setHeard((was) => (JSON.stringify(was) === JSON.stringify(h) ? was : h)), [])

  // A recording ends by itself: read again once it has.
  const until = view?.recordingUntil
  useEffect(() => {
    if (!until) return
    const timer = window.setTimeout(reload, Math.max(1000, new Date(until).getTime() - Date.now() + 1000))
    return () => window.clearTimeout(timer)
  }, [until, reload])

  // On a phone the tabs scroll sideways: the open one is kept in sight.
  const ready = !!view
  useEffect(() => { document.querySelector('.lg-tabs .active')?.scrollIntoView({ block: 'nearest', inline: 'nearest' }) }, [tab, ready])

  const change = async (body: LogSettingsChange, said?: string) => {
    setBusy(true)
    try {
      set(await changeLogSettings(http, body))
      if (said) toast(said)
      return true
    } catch (e) {
      toast(why(e), { tone: 'danger' })
      return false
    } finally { setBusy(false) }
  }
  const seen = useCallback((id: string) => {
    markCrashSeen(http, id).then(reload, (e) => toast(why(e), { tone: 'danger' }))
  }, [http, reload])

  const head = (
    <PageHead title={t('Logs')} desc={t('What the server writes down about its own work. It stays on this server unless you send it to someone.')}
      actions={view && <Button onClick={() => setSaving(true)}>{t('Save what just happened')}</Button>} />
  )
  if (!view) return <>{head}{failed ? <LoadFailed what={t('Logs')} why={why(failed)} retry={reload} /> : <Spinner />}</>
  const page: Page = { view, change, busy, reload }
  return (
    <>
      {head}
      <CrashBanner crashes={view.crashes} seen={seen} />
      {heard && inTrouble(heard) && <Trouble health={heard} />}
      {until && (
        <Notice title={t('Recording everything until {time}', { time: date(until, { timeStyle: 'short' }) })} action={<Button size="sm" busy={busy} onClick={() => void change({ recordMinutes: 0 }, t('Recording stopped'))}>{t('Stop')}</Button>}>
          {t('Every area and module is written down in full, including the titles of what is played.')}
        </Notice>
      )}
      <Tabs className="lg-tabs" label={t('Logs')} value={tab} panelId="logs-panel" items={TABS.map((x) => ({ value: x, label: tabName(x), to: tabLink(x) }))} />
      <div id="logs-panel" role="tabpanel" aria-label={tabName(tab)}>
        {tab === 'viewer' && <Viewer view={view} onHealth={onHealth} />}
        {tab === 'levels' && <Levels {...page} />}
        {tab === 'modules' && <Modules {...page} />}
        {tab === 'files' && <Files {...page} />}
        {tab === 'crashes' && <Crashes crashes={view.crashes} seen={seen} reload={reload} />}
        {tab === 'bundle' && <Bundle categories={view.categories} />}
      </div>
      {saving && <SaveNow close={() => setSaving(false)} done={reload} />}
    </>
  )
}

// The log itself in trouble, in plain words.
function Trouble({ health }: { health: LogHealth }) {
  return (
    <Notice tone="danger" title={t('The log has a problem')}>
      {health.problem && <p>{t('It can’t be written to its folder: {error}. Until that’s fixed, lines are kept only in memory, and the server keeps trying. Check the folder under Files.', { error: health.problem })}</p>}
      {!!health.problem && health.waiting > 0 && <p>{tn('{n} line is waiting to be written.', '{n} lines are waiting to be written.', health.waiting, { n: num(health.waiting) })}</p>}
      {health.dropped > 0 && <p>{tn('{n} line was left out because the disk couldn’t keep up.', '{n} lines were left out because the disk couldn’t keep up.', health.dropped, { n: num(health.dropped) })}</p>}
      {health.lowDisk && <p>{t('The disk is nearly full. Until there is room again, only warnings and errors are written, and old log files are removed.')}</p>}
      {health.quieted > 0 && <p>{tn('{n} line was left out because the disk was nearly full.', '{n} lines were left out because the disk was nearly full.', health.quieted, { n: num(health.quieted) })}</p>}
      {health.lost > 0 && <p>{tn('{n} line couldn’t be written and was lost.', '{n} lines couldn’t be written and were lost.', health.lost, { n: num(health.lost) })}</p>}
    </Notice>
  )
}

// A crash nobody has looked at, on every tab until someone does.
function CrashBanner({ crashes, seen }: { crashes: Crash[]; seen: (id: string) => void }) {
  const { newest, more } = unseen(crashes)
  if (!newest) return null
  const when = moment(newest.time)
  return (
    <div className="lg-banner bad" role="alert">
      <div className="lg-banner-text">
        <b>{newest.kind === 'panic' ? t('Part of the server crashed on {when}', { when }) : t('The server stopped unexpectedly on {when}', { when })}</b>
        {newest.summary && <p><bdi>{newest.summary}</bdi></p>}
        {more > 0 && <p>{tn('There is {count} more report you haven’t looked at.', 'There are {count} more reports you haven’t looked at.', more)}</p>}
      </div>
      <div className="lg-banner-actions">
        <LinkButton size="sm" to={crashLink(newest.id)}>{t('View')}</LinkButton>
        <Button size="sm" onClick={() => saveFile(BASE + getCrashPath(newest.id, { download: true }))}>{t('Download')}</Button>
        <Button size="sm" variant="ghost" icon={<IconCheck />} onClick={() => seen(newest.id)}>{t('Mark as seen')}</Button>
        <LinkButton size="sm" variant="ghost" to={tabLink('bundle')}>{t('Download all logs')}</LinkButton>
      </div>
    </div>
  )
}

// "Something just went wrong": keeps the last minutes before they're gone.
function SaveNow({ close, done }: { close: () => void; done: () => void }) {
  const { http } = useSession()
  const go = useNavigate()
  const [note, setNote] = useState('')
  const { form, failure, busy, problems, send } = useFormState<'note'>()
  return (
    <Dialog title={t('Save what just happened')} size="sm" onClose={close} description={t('Keeps the last minutes of the log as a report, under Crash reports and in the logs you download.')}>
      <form ref={form} className="ui-dialog-form" noValidate onSubmit={(e) => {
        e.preventDefault()
        if (busy) return
        void send(['note'], async () => {
          const made = await saveLogEvidence(http, { note: note.trim() || undefined })
          done(); close(); toast(t('Saved. It’s under Crash reports.'))
          go(crashLink(made.id))
        })
      }}>
        <Field label={t('What went wrong')} hint={t('If you like: a few words for whoever reads it.')} error={problems.note}>
          <Input value={note} maxLength={LIMITS.SaveRequest.note.maxLength} onChange={(e) => setNote(e.target.value)} />
        </Field>
        {failure && <div className="error" role="alert">{failure}</div>}
        <div className="actions app-actions">
          <Button variant="ghost" onClick={close}>{t('Cancel')}</Button>
          <Button type="submit" variant="primary" busy={busy}>{t('Save')}</Button>
        </div>
      </form>
    </Dialog>
  )
}
