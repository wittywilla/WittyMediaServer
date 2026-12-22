// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useCallback, useEffect, useRef, useState } from 'react'
import { useNavigate, useSearchParams } from 'react-router-dom'
import { num, t, tk, tx, date } from '../../../i18n'
import { Button, LinkButton } from '../../../ui/Button'
import { Tabs } from '../../../ui/Choice'
import { toast } from '../../../ui/Toast'
import { changeLogSettings, getLogSettings, markCrashSeen, saveLogEvidence, type LogHealth, type LogSettings } from '../../api/client.generated'
import { useReload } from '../../forms'
import { useSession } from '../../session'
import { LoadFailed, PageHead, Spinner } from '../../ui/parts'
import { why } from '../../words'
import { Bundle } from './Bundle'
import { CrashBanner, Crashes } from './Crashes'
import { Files } from './Files'
import { Modules } from './Modules'
import { Viewer } from './Viewer'
import { WhatToLog } from './WhatToLog'
import '../../../pages/settings/logs/logs.css'

// Settings → Logs: reading the log as it's written, how much each part of the server and each module records, the
// files, crash reports and the download for a bug report. The address says which tab, session or module, so a link can
// jump straight to one: /settings/logs?session=abc, /settings/logs?module=wittydvd.

const TABS = [
  { value: 'viewer', label: tk('Viewer') },
  { value: 'levels', label: tk('What to log') },
  { value: 'modules', label: tk('Modules') },
  { value: 'files', label: tk('Files') },
  { value: 'crashes', label: tk('Crash reports') },
  { value: 'bundle', label: tk('Download logs') },
]

// Logging itself in trouble, in plain words.
function healthProblems(h: LogHealth): string[] {
  const out: string[] = []
  if (h.problem) out.push(t("The log can't be written to its folder: {error}. Until that's fixed, lines are kept only in memory and on the console, and the server tries again every 30 seconds. Check the folder under Files.", { error: h.problem }))
  if (h.lowDisk) out.push(t('The disk holding the logs is nearly full. To save room only warnings and errors are being written, and old logs are being removed.'))
  if (h.lost) out.push(t('{count} lines could not be written to the log.', { count: num(h.lost) }))
  if (h.dropped) out.push(t('{count} lines were left out because the disk could not keep up.', { count: num(h.dropped) }))
  return out
}

export function Logs() {
  const { http } = useSession()
  const [params] = useSearchParams()
  const navigate = useNavigate()
  const { value: view, failed, reload, set } = useReload(() => getLogSettings(http))
  const [health, setHealth] = useState<LogHealth | null>(null)
  const [saving, setSaving] = useState(false)
  const asked = params.get('tab') || ''
  const tab = params.get('session') || params.get('module') ? 'viewer' : TABS.some((x) => x.value === asked) ? asked : 'viewer'
  const title = t('Logs')

  // The viewer's every answer carries this; only a change is worth drawing.
  const lastHealth = useRef('')
  const onHealth = useCallback((h: LogHealth) => {
    const s = JSON.stringify(h)
    if (s !== lastHealth.current) { lastHealth.current = s; setHealth(h) }
  }, [])
  useEffect(() => { if (view) onHealth(view.health) }, [view, onHealth])

  const markSeen = useCallback((id: string) => {
    markCrashSeen(http, id).then(() => set((v: LogSettings | null) => v && { ...v, crashes: v.crashes.map((c) => (c.id === id ? { ...c, seen: true } : c)) }))
      .catch((e) => toast(why(e), { tone: 'danger' }))
  }, [http, set])

  // On a phone the tabs scroll sideways: keep the open one in sight, for a deep link.
  useEffect(() => {
    const a = document.querySelector<HTMLElement>('.lg-tabs [aria-selected="true"]')
    if (a?.parentElement) a.parentElement.scrollLeft = a.offsetLeft - a.parentElement.offsetLeft - 16
  }, [tab, !view])

  if (!view) return <><PageHead title={title} />{failed ? <LoadFailed what={title} why={why(failed)} retry={reload} /> : <Spinner />}</>

  const problems = health ? healthProblems(health) : []
  const stopRecording = () => { changeLogSettings(http, { recordMinutes: 0 }).then(set).catch((e) => toast(why(e), { tone: 'danger' })) }
  // "Something just went wrong": keep the last minutes before they're gone.
  const saveNow = async () => {
    setSaving(true)
    try {
      const c = await saveLogEvidence(http, {})
      set(await getLogSettings(http))
      toast(t('Saved. It’s under Crash reports, and in the logs you download.'))
      navigate(`?tab=crashes&crash=${encodeURIComponent(c.id)}`)
    } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setSaving(false) }
  }
  return (
    <>
      <PageHead title={title} desc={t('Read, choose how much, download.')} actions={
        <>
          {tab !== 'bundle' && <LinkButton to="?tab=bundle" size="sm">{t('Download logs as ZIP')}</LinkButton>}
          <Button size="sm" busy={saving} onClick={() => void saveNow()} title={view.flight ? t('Keep the last 10 minutes, in full detail, before they’re gone.') : t('Keep what every part of the server is doing right now.')}>{saving ? t('Saving…') : t('Save what just happened')}</Button>
        </>
      } />
      <CrashBanner crashes={view.crashes} onSeen={markSeen} />
      {view.recordingUntil && (
        <div className="lg-banner" role="status">
          <div className="lg-banner-text">
            <b>{t('Recording everything until {time}', { time: date(view.recordingUntil, { hour: 'numeric', minute: '2-digit' }) })}</b>
            <p>{t('Try to make the problem happen now. Logging goes back to your usual settings by itself.')}</p>
          </div>
          <div className="lg-banner-actions"><Button size="sm" onClick={stopRecording}>{t('Stop now')}</Button></div>
        </div>
      )}
      {problems.length > 0 && (
        <div className="lg-banner bad" role="alert">
          <div className="lg-banner-text"><b>{t('Logging has a problem')}</b>{problems.map((p) => <p key={p}>{p}</p>)}</div>
        </div>
      )}
      <Tabs className="lg-tabs" label={t('Logs')} value={tab} panelId="lg-panel" items={TABS.map((x) => ({ value: x.value, label: tx(x.label), to: x.value === 'viewer' ? '?' : `?tab=${x.value}` }))} />
      <div id="lg-panel" role="tabpanel" aria-label={tx(TABS.find((x) => x.value === tab)!.label)}>
        {tab === 'viewer' && <Viewer categories={view.categories} modules={view.modules} kinds={view.kinds} onHealth={onHealth} />}
        {tab === 'levels' && <WhatToLog view={view} onView={set} />}
        {tab === 'modules' && <Modules view={view} onView={set} />}
        {tab === 'files' && <Files view={view} onView={set} reload={reload} />}
        {tab === 'crashes' && <Crashes crashes={view.crashes} reload={reload} onSeen={markSeen} />}
        {tab === 'bundle' && <Bundle />}
      </div>
    </>
  )
}
