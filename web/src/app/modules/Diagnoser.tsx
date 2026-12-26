// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Disc check: which disc, how far to look, and what was found, in plain words first.
import { useEffect, useState } from 'react'
import { useSearchParams } from 'react-router-dom'
import { t, tn } from '../../i18n'
import { Button } from '../../ui/Button'
import { Switch } from '../../ui/Field'
import {
  cancelDiagnoserJob, checkDisc, getDiagnoserJob, getDiagnoserReportText, listDiagnoserDiscs, listDiagnoserJobs,
  type DiagnoserJob,
} from '../api/client.generated'
import { GetModule } from '../files/Browse'
import { DiscArt, DiscPicker, discKind, type PickedDisc } from '../files/DiscPicker'
import { useReload } from '../forms'
import { useWhile } from '../restart'
import { useSession } from '../session'
import { Bar, LoadFailed, PageHead, Row, Section, Spinner } from '../ui/parts'
import { why } from '../words'
import './diagnoser.css'

const CHECKER: Record<string, { id: string; name: string }> = { dvd: { id: 'wittydvd', name: 'WittyDVD' }, bluray: { id: 'wittybluray', name: 'WittyBluray' }, cd: { id: 'wittycd', name: 'WittyCD' } }

const running = (j: DiagnoserJob) => j.report.state === 'queued' || j.report.state === 'running'

type Depth = 'quick' | 'every' | 'damage'
const DEPTHS: { id: Depth; title: () => string; text: () => string; crawl: boolean; damage: boolean }[] = [
  { id: 'quick', title: () => t('Quick'), text: () => t('The main title and menus. About a minute.'), crawl: false, damage: false },
  { id: 'every', title: () => t('Every title and menu'), text: () => t('Follows all of them. Several minutes.'), crawl: true, damage: false },
  { id: 'damage', title: () => t('Everything including damage'), text: () => t('Reads every part of the disc. It can take as long as watching it.'), crawl: true, damage: true },
]

/** /settings/diagnoser: checks a disc folder or disc image with the module that reads its kind. It changes nothing.
    With ?item= the disc is that title's, as its menu asks. */
export function Diagnoser() {
  const { http } = useSession()
  const [search, setSearch] = useSearchParams()
  const [disc, setDisc] = useState<PickedDisc | null>(null)
  const [depth, setDepth] = useState<Depth>('quick')
  const [job, setJob] = useState<DiagnoserJob | null>(null)
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState('')
  const held = useReload(() => listDiagnoserDiscs(http))
  const past = useReload(() => listDiagnoserJobs(http))
  const asked = search.get('item')

  useEffect(() => {
    const found = asked && held.value?.discs.find((d) => d.itemId === asked)
    if (found) setDisc({ path: found.path, title: found.title, kind: found.kind, item: found.itemId })
  }, [asked, held.value])

  useWhile(!!job && running(job), 1500, () => {
    getDiagnoserJob(http, job!.report.id).then((now) => { setJob(now); if (!running(now)) past.reload() }, (e) => setFailure(why(e)))
  })
  const run = async (call: () => Promise<DiagnoserJob>) => {
    setBusy(true)
    setFailure('')
    try { setJob(await call()) } catch (e) { setFailure(why(e)) }
    setBusy(false)
  }
  const check = () => {
    const how = DEPTHS.find((d) => d.id === depth)!
    void run(() => checkDisc(http, { path: disc!.path, crawl: how.crawl, damage: how.damage }))
  }
  const change = () => { setDisc(null); setJob(null); setFailure(''); if (asked) setSearch({}, { replace: true }) }
  // Known before anything is pressed, for a disc whose kind is known.
  const missing = disc && CHECKER[disc.kind] && held.value && !held.value.checks.includes(disc.kind) ? CHECKER[disc.kind] : undefined
  const checking = !!job && running(job)

  return (
    <div className="dc">
      <PageHead title={t('Disc check')} desc={t('Checks a disc folder or disc image and says what is wrong. It changes nothing.')} />
      <h2>{t('Which disc?')}</h2>
      {!disc ? (
        held.value ? <DiscPicker discs={held.value.discs} onPick={setDisc} />
          : held.failed ? <LoadFailed what={t('Your discs')} why={why(held.failed)} retry={held.reload} />
          : <Spinner />
      ) : (
        <>
          <div className="dc-chosen">
            <DiscArt item={disc.item} />
            <div>
              <b><bdi>{disc.title}</bdi></b>
              {disc.kind && <span className="muted">{discKind(disc.kind)}</span>}
              <small className="muted"><bdi>{disc.path}</bdi></small>
            </div>
            <Button disabled={checking} onClick={change}>{t('Change')}</Button>
          </div>
          <h2 id="dc-depth">{t('How far to look')}</h2>
          <div className="dc-depths" role="radiogroup" aria-labelledby="dc-depth">
            {DEPTHS.map((d) => (
              <label key={d.id} className={depth === d.id ? 'on' : undefined}>
                <input type="radio" name="depth" checked={depth === d.id} disabled={checking} onChange={() => setDepth(d.id)} />
                <b>{d.title()}</b><span className="muted">{d.text()}</span>
              </label>
            ))}
          </div>
          {missing && (
            <div className="dc-missing" role="status">
              <p>{t('No module for this kind of disc is installed. {name} checks it.', { name: missing.name })}</p>
              <GetModule id={missing.id} label={t('Get {name}', { name: missing.name })} else={t('It can be added later in Settings, Modules.')} />
            </div>
          )}
          <div className="dc-go">
            <Button variant="primary" size="big" busy={busy || checking} disabled={!!missing} onClick={check}>{t('Check this disc')}</Button>
          </div>
        </>
      )}
      {failure && <div className="error" role="alert">{failure}</div>}
      {job && <Report job={job} busy={busy} stop={() => void run(() => cancelDiagnoserJob(http, job.report.id))} />}
      {!!past.value?.jobs.filter((j) => j.report.kind === 'disc').length && (
        <Section title={t('Earlier checks')}>
          {past.value.jobs.filter((j) => j.report.kind === 'disc').map((j) => (
            <Row key={j.report.id} label={<bdi>{j.report.label ?? j.report.subject}</bdi>}>
              <Button size="sm" disabled={busy} aria-label={t('Open the check of {name}', { name: j.report.label ?? j.report.subject })} onClick={() => void run(() => getDiagnoserJob(http, j.report.id))}>{t('Open')}</Button>
            </Row>
          ))}
        </Section>
      )}
    </div>
  )
}

const severity = (s: string) => (s === 'problem' ? t('Problem') : s === 'warn' ? t('Warning') : s === 'info' ? t('Note') : t('Fine'))

/** The result in one plain sentence. */
const verdict = (job: DiagnoserJob): string => {
  const { problem, warn } = job.report.counts
  if (job.report.state === 'cancelled') return t('The check was stopped. This is what it had found.')
  if (problem) return tn('{count} problem was found.', '{count} problems were found.', problem)
  if (warn) return tn('No problem, but {count} thing to look at.', 'No problem, but {count} things to look at.', warn)
  return t('No problems were found.')
}

function Report({ job, busy, stop }: { job: DiagnoserJob; busy: boolean; stop: () => void }) {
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
    <section className="dc-result" aria-label={t('What was found')}>
      <div role="status">
        {running(job) ? <><p className="dc-verdict">{job.position ? t('Waiting its turn') : job.phase || t('Checking')}</p><Bar value={job.fraction * 100} label={t('How far the check is')} /><Button busy={busy} onClick={stop}>{t('Stop')}</Button></>
          : <p className={'dc-verdict' + (r.counts.problem ? ' bad' : r.counts.warn ? ' warn' : '')}>{verdict(job)}</p>}
      </div>
      {failure && <div className="error" role="alert">{failure}</div>}
      {!running(job) && r.findings.length > 0 && (
        <details>
          <summary>{t('Details')}</summary>
          {r.findings.map((f, i) => (
            <Row key={i} label={<><span className={'set-pill' + (f.severity === 'problem' || f.severity === 'warn' ? ' warn' : '')}>{severity(f.severity)}</span> {f.title}</>}
              desc={<>{f.what}{f.fix && <><br />{f.fix}</>}{!hide && f.names?.map((n) => <span key={n}><br /><bdi>{n}</bdi></span>)}</>} />
          ))}
          <Row label={t('Hide disc name and file names')} desc={t('For a report you mean to show someone else.')}>
            <Switch label={t('Hide disc name and file names')} checked={hide} onChange={setHide} />
          </Row>
        </details>
      )}
      {!running(job) && job.saved && <Button size="sm" onClick={() => void download()}>{t('Download the report')}</Button>}
    </section>
  )
}
