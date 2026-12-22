// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react'
import { useSearchParams } from 'react-router-dom'
import '../../pages/settings/repair.css'
import { date, t, tn } from '../../i18n'
import FindingCard from '../../pages/settings/FindingCard'
import { Button } from '../../ui/Button'
import { Tabs } from '../../ui/Choice'
import { Field, Input } from '../../ui/Field'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import {
  applyRepairFixes, getRepair, LIMITS, remapFolder, restartForRepair, runHealthChecks,
  type RemapPlan, type RepairArea, type RepairFixRequest, type RepairIssue, type RepairReport, type RepairSafety, type RepairView,
} from '../api/client.generated'
import { useFormState } from '../forms'
import { useSession } from '../session'
import { Bar, LoadFailed, PageHead, Row, Section, Spinner } from '../ui/parts'
import { why } from '../words'
import { Restarting } from './Restarting'
import { MetadataFolderSection } from './server/MetadataFolder'

// Repair: the same doctor as `wittymediaserver doctor`, for someone who'd rather not open a terminal. It looks first and
// says what it found and what each fix does, and nothing changes until someone presses a fix. The server does the work,
// so this page can be left and come back to.

const POLL_MS = 1200
const AREAS: RepairArea[] = ['data', 'metadata', 'modules', 'install', 'features']

const areaWords = (area: RepairArea): { title: string; desc: string } => {
  switch (area) {
    case 'data': return { title: t('The database and data folder'), desc: t('Everything the server knows is kept here.') }
    case 'metadata': return { title: t('Metadata'), desc: t('Titles, matches, artwork and the files beside your media.') }
    case 'modules': return { title: t('Modules'), desc: t('What’s installed, whether it’s whole, and whether it’s signed.') }
    case 'install': return { title: t('The install'), desc: t('FFmpeg, folders, disk space, the port and the firewall.') }
    default: return { title: t('Features'), desc: t('What parts of the server and its modules need to work.') }
  }
}
const safetyWord = (s: RepairSafety) => s === 'safe' ? t('Safe') : s === 'careful' ? t('Backed up first') : t('You’ll need to do this yourself')
const when = (at: string) => date(at, { dateStyle: 'medium', timeStyle: 'short' })

function countsLine(r: RepairReport) {
  const line = [
    r.problems ? tn('{count} problem', '{count} problems', r.problems) : '',
    r.warnings ? tn('{count} warning', '{count} warnings', r.warnings) : '',
    r.notes ? tn('{count} note', '{count} notes', r.notes) : '',
  ].filter(Boolean).join(', ')
  return line ? t('Found {list}.', { list: line }) : t('Everything looks fine.')
}

/** Repair, in two tabs: the check, and the metadata files to fix by hand (`?tab=files`). */
export function Repair() {
  const [params] = useSearchParams()
  const tab = params.get('tab') === 'files' ? 'files' : 'check'
  return (
    <>
      <Tabs label={t('Repair')} value={tab} panelId="repair-panel" items={[{ value: 'check', label: t('Check'), to: '/settings/repair' }, { value: 'files', label: t('Files'), to: '/settings/repair?tab=files' }]} />
      <div id="repair-panel" role="tabpanel" aria-label={tab === 'files' ? t('Files') : t('Check')}>
        {tab === 'files' ? <><PageHead title={t('Repair')} desc={t('Fix what the server knows about a title in a plain text file, with any text editor.')} /><MetadataFolderSection /></> : <Check />}
      </div>
    </>
  )
}

function Check() {
  const { http } = useSession()
  const [view, setView] = useState<RepairView | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const [failure, setFailure] = useState('')
  const [sending, setSending] = useState('')
  const [restarting, setRestarting] = useState(false)
  const [from, setFrom] = useState('')
  const summary = useRef<HTMLParagraphElement>(null)
  const moved = useRef<HTMLDivElement>(null)
  const wasRunning = useRef(false)

  const show = useCallback((v: RepairView) => {
    setView(v)
    setFailed(null)
    // Just finished: the keyboard goes to the answer, and a screen reader reads it.
    if (wasRunning.current && !v.running) requestAnimationFrame(() => summary.current?.focus())
    wasRunning.current = !!v.running
  }, [])
  const load = useCallback(() => getRepair(http).then(show, setFailed), [http, show])
  useEffect(() => { void load() }, [load])

  // Asks only while something runs and someone can see the answer.
  const running = view?.running
  const going = !!running
  useEffect(() => {
    if (!going) return
    const tick = () => { if (document.visibilityState === 'visible') void load() }
    const timer = setInterval(tick, POLL_MS)
    document.addEventListener('visibilitychange', tick)
    return () => { clearInterval(timer); document.removeEventListener('visibilitychange', tick) }
  }, [going, load])

  const act = async (what: string, run: () => Promise<RepairView>) => {
    if (sending) return
    setFailure('')
    setSending(what)
    // Even a check that ends at once moves the keyboard to what it found.
    try { const v = await run(); wasRunning.current = true; show(v) } catch (e) { setFailure(why(e)) } finally { setSending('') }
  }
  const check = () => act('check', () => runHealthChecks(http, {}))
  const fix = (what: string, body: RepairFixRequest) => act(what, () => applyRepairFixes(http, body))
  const restart = async () => {
    const yes = await ask({
      title: t('Restart the server?'),
      body: t('The new database takes over when the server next starts, and anyone watching is interrupted.'),
      confirm: t('Restart'),
    })
    if (!yes) return
    try { await restartForRepair(http); setRestarting(true) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  const whereWasIt = (path: string) => {
    setFrom(path)
    requestAnimationFrame(() => { moved.current?.scrollIntoView({ block: 'start' }); moved.current?.querySelector('input')?.focus() })
  }

  const title = t('Repair')
  if (restarting) return <Restarting title={title} words={t('The server is restarting to finish the repair, which can take a minute.')} late={t('The server hasn’t come back. Start it again by hand: the repair finishes as it starts.')} />
  if (!view) return failed ? <><PageHead title={title} /><LoadFailed what={title} why={why(failed)} retry={() => void load()} /></> : <><PageHead title={title} /><Spinner /></>

  const report = view.report
  const safe = report?.issues.filter((i) => i.safety === 'safe' && i.canFix).length ?? 0
  const copy = view.results.find((r) => r.copy)?.copy
  const last = view.lastRepair
  return (
    <>
      <PageHead title={title} desc={t('Finds and fixes problems with your metadata, the database, modules and this install, and works from the command line too if the server won’t start. It only looks until you press a fix, and a safety copy is made first.')} />
      {last && (last.ok
        ? <Section title={t('The repaired database is in use')}><div className="set-prose"><p>{t('It took over on {time}. The old file is kept in {path}.', { time: when(last.at), path: last.kept ?? '' })}</p></div></Section>
        : <div className="error" role="alert">{t('The repaired database couldn’t take over: {error} The old database is still in use. Run the check again.', { error: last.error ?? '' })}</div>)}
      <Section title={t('Check this server')} desc={t('Your media files are never changed or removed.')}>
        <div className="app-pad">
          {running && (
            <div role="status">
              <p className="dgn-phase">{running.step || t('Working…')}</p>
              <Bar value={running.percent} label={t('How far along it is')} />
            </div>
          )}
          {failure && <div className="error" role="alert">{failure}</div>}
          {report && !running && (
            <>
              <p ref={summary} className="rp-summary" tabIndex={-1} role="status">{countsLine(report)} {report.fixable > 0 && t('{count} can be fixed from here.', { count: report.fixable })}</p>
              <p className="set-row-desc">{t('Last checked {time}', { time: when(report.at) })}</p>
            </>
          )}
          <div className="rp-actions">
            {safe > 0 && !running && <Button variant="primary" busy={sending === 'safe'} onClick={() => void fix('safe', { allSafe: true })}>{t('Fix everything that’s safe ({count})', { count: safe })}</Button>}
            <Button variant={safe > 0 ? 'default' : 'primary'} busy={sending === 'check'} disabled={going} onClick={() => void check()}>{running?.doing === 'check' ? t('Checking…') : report ? t('Check again') : t('Check this server')}</Button>
          </div>
        </div>
      </Section>
      {view.restartNeeded && (
        <Section title={t('A restart finishes the repair')}>
          <Row label={t('The new database takes over when the server next starts, and anyone watching is interrupted.')}>
            <Button onClick={() => void restart()}>{t('Restart now')}</Button>
          </Row>
        </Section>
      )}
      {view.results.length > 0 && (
        <Section title={t('What was done')}>
          {view.results.map((r) => <Row key={r.key} label={r.ok ? t('Fixed: {title}', { title: r.title }) : t('Not fixed: {title}', { title: r.title })} desc={r.ok ? r.done : r.error} />)}
          {copy && <p className="set-row-desc app-pad">{t('Safety copy: {path}', { path: copy })}</p>}
        </Section>
      )}
      {report && AREAS.map((area) => {
        const found = report.issues.filter((i) => i.area === area)
        if (!found.length) return null
        const words = areaWords(area)
        return (
          <Section key={area} title={words.title} desc={words.desc}>
            <div className="dgn-cards">
              {found.map((i) => <Issue key={i.key} issue={i} busy={going || !!sending} fix={(option) => void fix(i.key, { keys: [i.key], option })} moved={whereWasIt} />)}
            </div>
          </Section>
        )
      })}
      {report && report.issues.length === 0 && !running && (
        <Section title={t('Nothing to report')}><div className="set-prose"><p>{tn('{count} check looked at this server and found nothing wrong.', '{count} checks looked at this server and found nothing wrong.', report.checks.length)}</p></div></Section>
      )}
      <div ref={moved} className="rp-anchor"><Remap from={from} setFrom={setFrom} done={() => void check()} /></div>
      {view.copies.length > 0 && (
        <Section title={t('Safety copies')} desc={t('Made before a repair. The newest five are kept, in the backups folder inside the data folder. What a repair removed is in each one’s removed folder.')}>
          <ul className="app-paths app-pad">{view.copies.map((c) => <li key={c}>{c}</li>)}</ul>
        </Section>
      )}
    </>
  )
}

// One thing the check found. A fix that isn't marked safe takes the password, which the server asks for.
function Issue({ issue: i, busy, fix, moved }: { issue: RepairIssue; busy: boolean; fix: (option?: string) => void; moved: (from: string) => void }) {
  const badge = i.notChecked ? <span className="rp-safety">{t('Not checked')}</span> : <span className={'rp-safety ' + i.safety}>{safetyWord(i.safety)}</span>
  return (
    <FindingCard f={{ ...i, severity: i.severity as 'ok' | 'info' | 'warn' | 'problem' }} fixLabel={i.safety === 'manual' ? t('What to do') : t('What the fix does')} badge={badge}>
      {i.steps.length > 0 && <ol className="rp-steps">{i.steps.map((s, n) => <li key={n}>{s}</li>)}</ol>}
      {(i.canFix || i.input === 'remap') && (
        <div className="rp-actions">
          {i.canFix && <Button disabled={busy} onClick={() => fix()} aria-label={t('Fix this: {title}', { title: i.title })}>{t('Fix this')}</Button>}
          {i.canFix && i.options.map((o) => <Button key={o.id} variant="ghost" disabled={busy} title={o.what} onClick={() => fix(o.id)}>{o.label}</Button>)}
          {i.input === 'remap' && <Button onClick={() => moved(i.details[0] ?? '')}>{t('Tell it where the folder went')}</Button>}
        </div>
      )}
    </FindingCard>
  )
}

function Remap({ from, setFrom, done }: { from: string; setFrom: (s: string) => void; done: () => void }) {
  const { http } = useSession()
  const [to, setTo] = useState('')
  const [plan, setPlan] = useState<RemapPlan | null>(null)
  const { form, problems, failure, busy, check, send } = useFormState<'from' | 'to'>()
  useEffect(() => { setPlan(null) }, [from, to])

  const look = async (e: FormEvent) => {
    e.preventDefault()
    if (busy) return
    const found: { from?: string; to?: string } = {}
    if (!from.trim()) found.from = t('Type the folder it was in.')
    if (!to.trim()) found.to = t('Type the folder it’s in now.')
    if (!check(found)) return
    await send(['from', 'to'], async () => setPlan(await remapFolder(http, { from: from.trim(), to: to.trim(), apply: false })))
  }
  const move = () => send(['from', 'to'], async () => {
    const p = await remapFolder(http, { from: from.trim(), to: to.trim(), apply: true })
    setPlan(p)
    if (p.applied) { toast(t('The folder was moved. Scan the library to pick up anything new.')); done() }
  })
  return (
    <Section title={t('Moved a drive?')} desc={t('If a library’s folder is now somewhere else, this changes where the server looks, and everything it knows about those titles stays: watch progress, matches and your edits. Your files aren’t touched.')}>
      <form ref={form} className="ui-dialog-form app-pad" noValidate onSubmit={look}>
        <Field label={t('Where it was')} required error={problems.from}>
          <Input value={from} placeholder="D:\Movies" autoComplete="off" spellCheck={false} maxLength={LIMITS.RemapRequest.from.maxLength} onChange={(e) => setFrom(e.target.value)} />
        </Field>
        <Field label={t('Where it is now')} required error={problems.to}>
          <Input value={to} placeholder="E:\Movies" autoComplete="off" spellCheck={false} maxLength={LIMITS.RemapRequest.to.maxLength} onChange={(e) => setTo(e.target.value)} />
        </Field>
        {failure && <div className="error" role="alert">{failure}</div>}
        <div><Button type="submit" busy={busy}>{t('See what would change')}</Button></div>
        {plan && <PlanShown plan={plan} busy={busy} move={() => void move()} />}
      </form>
    </Section>
  )
}

function PlanShown({ plan: p, busy, move }: { plan: RemapPlan; busy: boolean; move: () => void }) {
  if (p.applied) return <p role="status">{t('Done. Safety copy: {path}', { path: p.copy ?? '' })}</p>
  return (
    <div role="status">
      {p.why && <p>{p.why}</p>}
      {p.roots > 0 && <p>{t('{folders}, and about {count} values in all.', { folders: tn('One library folder changes', '{count} library folders change', p.roots), count: p.rows })}</p>}
      {p.checked > 0 && <p>{t('It looked for {checked} files, and {found} are in the new place.', { checked: p.checked, found: p.found })}</p>}
      {p.sample.length > 0 && <><b>{t('Found')}</b><ul className="app-paths">{p.sample.map((x) => <li key={x}>{x}</li>)}</ul></>}
      {p.notFound.length > 0 && <><b>{t('Not found')}</b><ul className="app-paths">{p.notFound.map((x) => <li key={x}>{x}</li>)}</ul></>}
      {p.canApply && <div className="rp-actions"><Button variant="primary" busy={busy} onClick={move}>{t('Move it')}</Button></div>}
    </div>
  )
}
