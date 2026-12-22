// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useState } from 'react'
import { t, tn } from '../../i18n'
import { fileSizeText } from '../../sizeText'
import { Button } from '../../ui/Button'
import { Switch } from '../../ui/Field'
import {
  cancelDiagnoserJob, checkDisc, getDiagnoserJob, getDiagnoserReportText, listDiagnoserJobs, listFolder,
  type DiagnoserJob,
} from '../api/client.generated'
import { useReload } from '../forms'
import { useWhile } from '../restart'
import { useSession } from '../session'
import { Bar, LoadFailed, PageHead, Row, Section, Spinner, Tick } from '../ui/parts'
import { why } from '../words'

const running = (j: DiagnoserJob) => j.report.state === 'queued' || j.report.state === 'running'

/** /settings/diagnoser: checks a disc folder or disc image with the module that reads its kind. It changes nothing. */
export function Diagnoser() {
  const { http } = useSession()
  const [at, setAt] = useState('')
  const [job, setJob] = useState<DiagnoserJob | null>(null)
  const [crawl, setCrawl] = useState(false)
  const [damage, setDamage] = useState(false)
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState('')
  const folder = useReload(() => listFolder(http, { ...(at ? { path: at } : {}), discs: true }))
  useEffect(folder.reload, [at]) // eslint-disable-line react-hooks/exhaustive-deps
  const past = useReload(() => listDiagnoserJobs(http))

  useWhile(!!job && running(job), 1500, () => {
    getDiagnoserJob(http, job!.report.id).then((now) => { setJob(now); if (!running(now)) past.reload() }, (e) => setFailure(why(e)))
  })
  const run = async (call: () => Promise<DiagnoserJob>) => {
    setBusy(true)
    setFailure('')
    try { setJob(await call()) } catch (e) { setFailure(why(e)) }
    setBusy(false)
  }
  const check = (path: string) => void run(() => checkDisc(http, { path, crawl, damage }))
  const list = folder.value
  return (
    <>
      <PageHead title={t('Disc check')} desc={t('Looks a disc folder or disc image over and says what is wrong with it. It changes nothing.')} />
      <Section title={t('How far to look')}>
        <Tick checked={crawl} onChange={setCrawl} title={t('Every title and menu')} text={t('Not only the main ones. It takes longer.')} />
        <Tick checked={damage} onChange={setDamage} title={t('Look for damage')} text={t('Every part of the disc is read. It takes much longer.')} />
      </Section>
      {failure && <div className="error" role="alert">{failure}</div>}
      {job && <Report job={job} busy={busy} cancel={() => void run(() => cancelDiagnoserJob(http, job.report.id))} />}
      <Section title={t('Pick a disc')} desc={list?.path && <bdi>{list.path}</bdi>}
        actions={list?.path && <><Button size="sm" variant="ghost" onClick={() => setAt('')}>{t('All places')}</Button>{list.parent !== undefined && <Button size="sm" onClick={() => setAt(list.parent!)}>{t('Up')}</Button>}</>}>
        {!list ? (folder.failed ? <LoadFailed what={t('This folder')} why={why(folder.failed)} retry={folder.reload} /> : <Spinner />) : (
          <>
            {!list.path && list.places.map((p) => <Row key={p.path} label={<Button size="sm" variant="ghost" onClick={() => setAt(p.path)}><bdi>{p.path}</bdi></Button>} />)}
            {!!list.path && !list.entries.length && <p className="muted">{t('No folders or disc images here.')}</p>}
            {list.entries.map((e) => (
              <Row key={e.path} label={e.dir ? <Button size="sm" variant="ghost" onClick={() => setAt(e.path)}><bdi>{e.name}</bdi></Button> : <bdi>{e.name}</bdi>}
                desc={e.size !== undefined ? fileSizeText(e.size) : undefined}>
                {e.disc && <Button size="sm" disabled={busy || (!!job && running(job))} aria-label={t('Check {name}', { name: e.name })} onClick={() => check(e.path)}>{t('Check')}</Button>}
              </Row>
            ))}
            {list.more && <p className="muted">{t('There are more here than the list holds.')}</p>}
          </>
        )}
      </Section>
      {!!past.value?.jobs.filter((j) => j.report.kind === 'disc').length && (
        <Section title={t('Earlier checks')}>
          {past.value.jobs.filter((j) => j.report.kind === 'disc').map((j) => (
            <Row key={j.report.id} label={<bdi>{j.report.label ?? j.report.subject}</bdi>}>
              <Button size="sm" disabled={busy} aria-label={t('Open the check of {name}', { name: j.report.label ?? j.report.subject })} onClick={() => void run(() => getDiagnoserJob(http, j.report.id))}>{t('Open')}</Button>
            </Row>
          ))}
        </Section>
      )}
    </>
  )
}

const severity = (s: string) => (s === 'problem' ? t('Problem') : s === 'warn' ? t('Warning') : s === 'info' ? t('Note') : t('Fine'))

function Report({ job, busy, cancel }: { job: DiagnoserJob; busy: boolean; cancel: () => void }) {
  const { http } = useSession()
  const [hide, setHide] = useState(false)
  const [failure, setFailure] = useState('')
  const r = job.report
  const download = async () => {
    setFailure('')
    try {
      const url = URL.createObjectURL(await (await getDiagnoserReportText(http, r.id, { redact: hide, download: true })).blob())
      const link = document.createElement('a')
      link.href = url
      link.download = 'disc-check.txt'
      link.click()
      URL.revokeObjectURL(url)
    } catch (e) { setFailure(why(e)) }
  }
  return (
    <Section title={running(job) ? t('Checking') : t('What was found')} desc={!hide && r.label && <bdi>{r.label}</bdi>}
      actions={running(job) ? <Button size="sm" busy={busy} onClick={cancel}>{t('Cancel')}</Button>
        : job.saved && <Button size="sm" onClick={() => void download()}>{t('Download the report')}</Button>}>
      <Row label={t('Hide disc name and file names')} desc={t('For a report you mean to show someone else.')}>
        <Switch label={t('Hide disc name and file names')} checked={hide} onChange={setHide} />
      </Row>
      <div role="status">
        {running(job) ? <><p>{job.position ? t('Waiting its turn') : job.phase}</p><Bar value={job.fraction * 100} label={t('How far the check is')} /></>
          : <p>{r.findings.length ? tn('{count} finding', '{count} findings', r.findings.length) : t('Nothing to report.')}</p>}
      </div>
      {failure && <div className="error" role="alert">{failure}</div>}
      {r.findings.map((f, i) => (
        <Row key={i} label={<><span className={'set-pill' + (f.severity === 'problem' || f.severity === 'warn' ? ' warn' : '')}>{severity(f.severity)}</span> {f.title}</>}
          desc={<>{f.what}{f.fix && <><br />{f.fix}</>}{!hide && f.names?.map((n) => <span key={n}><br /><bdi>{n}</bdi></span>)}</>} />
      ))}
    </Section>
  )
}
