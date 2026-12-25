// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Trying a file, checking and converting a whole library, what came of it, and the originals that were kept.
import { useEffect, useState } from 'react'
import { Link } from 'react-router-dom'
import { date, num, t, tn } from '../../../i18n'
import { Button } from '../../../ui/Button'
import { Field, Input, Select } from '../../../ui/Field'
import { ask } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import {
  deleteConversionLeftover, listConversionFiles, listConversionItems, listConversionLeftovers, listConversionRuns, previewConversion, sampleConversion,
  startConversion, undoConversion, useConvertedCopy,
  type ConversionFile, type ConversionLibrary, type ConversionPlan, type ConversionPreview, type ConversionRule, type ConversionRun, type ConversionSample,
} from '../../api/client.generated'
import { useChanges } from '../../events'
import { useReload } from '../../forms'
import { useSession } from '../../session'
import { LoadFailed, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import { cantStart } from './convertModel'
import './server.css'

const gb = (n: number) => (n >= 1e9 ? t('{n} GB', { n: num(n / 1e9, { maximumFractionDigits: 1 }) }) : t('{n} MB', { n: num(n / 1e6, { maximumFractionDigits: 0 }) }))
const minutes = (s: number) => tn('{count} minute', '{count} minutes', Math.max(1, Math.round(s / 60)))
const nameOf = (path: string) => path.split(/[\\/]/).pop() ?? path

function Plan({ plan }: { plan: ConversionPlan }) {
  const verdicts: Record<string, string> = { convert: t('Will be converted'), remux: t('Will be tidied'), skip: t('Nothing to do'), refuse: t('Left alone') }
  const actions: Record<string, string> = { keep: t('Keep'), convert: t('Convert'), drop: t('Remove'), add: t('Add'), burn: t('Burn in'), export: t('Save beside'), embed: t('Move inside'), leave: t('Leave') }
  return (
    <div>
      <p><b>{verdicts[plan.verdict] ?? plan.verdict}.</b> {plan.reason}</p>
      {plan.warnings.map((w) => <p key={w} className="set-note bad">{w}</p>)}
      {plan.notes.map((w) => <p key={w} className="srv-muted">{w}</p>)}
      <ul className="srv-list">
        {plan.steps.map((s, i) => (
          <li key={i}>
            <b>{actions[s.action] ?? s.action}</b> {s.to && s.action !== 'keep' ? t('{old} becomes {new}', { old: s.from, new: s.to }) : s.from}
            {s.why && <span className="srv-muted">{s.why}</span>}
          </li>
        ))}
      </ul>
    </div>
  )
}

export function TryOneFile({ lib, rule }: { lib: ConversionLibrary; rule: ConversionRule }) {
  const { http } = useSession()
  const [search, setSearch] = useState('')
  const items = useReload(() => listConversionItems(http, lib.id, { search: search || undefined }))
  const [chosen, setChosen] = useState('')
  const [preview, setPreview] = useState<ConversionPreview | null>(null)
  const [sample, setSample] = useState<ConversionSample | null>(null)
  const [busy, setBusy] = useState('')
  const [error, setError] = useState('')
  useEffect(() => { const timer = window.setTimeout(items.reload, 250); return () => window.clearTimeout(timer) }, [search]) // eslint-disable-line react-hooks/exhaustive-deps
  const list = items.value?.items ?? []
  const item = list.some((x) => x.id === chosen) ? chosen : list[0]?.id ?? ''
  // A changed recipe makes what's shown out of date.
  useEffect(() => { setPreview(null); setSample(null); setError('') }, [rule.policy, item])
  const run = async (what: 'preview' | 'sample') => {
    setBusy(what); setError('')
    try {
      if (what === 'preview') { setPreview(await previewConversion(http, lib.id, { item, policy: rule.policy })); setSample(null) }
      else setSample(await sampleConversion(http, lib.id, { item, policy: rule.policy }))
    } catch (e) { setError(why(e)) } finally { setBusy('') }
  }
  return (
    <Section id="conversion-try" title={t('Try it on one file')} desc={t('Shows what would become of each track. Nothing is changed.')}>
      <Field label={t('Find a file')}><Input value={search} maxLength={200} placeholder={t('Part of its title')} onChange={(e) => setSearch(e.target.value)} /></Field>
      <Field label={t('File')}>
        <Select value={item} disabled={!list.length} onChange={(e) => setChosen(e.target.value)} options={list.length ? list.map((i) => ({ value: i.id, label: i.title })) : [{ value: '', label: t('Nothing found') }]} />
      </Field>
      <div className="srv-actions">
        <Button variant="primary" disabled={!item} busy={busy === 'preview'} onClick={() => void run('preview')}>{t('Show what would happen')}</Button>
        {preview?.parts.some((p) => p.plan.verdict === 'convert' || p.plan.verdict === 'remux') && <Button busy={busy === 'sample'} onClick={() => void run('sample')}>{t('Time a 20-second test')}</Button>}
      </div>
      {error && <p className="set-note bad" role="alert">{error}</p>}
      <div role="status">
        {sample && <p className="set-note ok">{t('{seconds} seconds took {took}, or {speed} times real time. The whole movie would take about {time} and come to about {size}.', { seconds: num(Math.round(sample.seconds)), took: tn('{count} second', '{count} seconds', Math.max(1, Math.round(sample.took))), speed: num(sample.speed, { maximumFractionDigits: 1 }), time: minutes(sample.estFileSeconds), size: gb(sample.estFileBytes) })}</p>}
        {preview?.parts.map((p, i) => <div key={p.path}>{preview.parts.length > 1 && <h3>{t('Part {n}', { n: i + 1 })}</h3>}<Plan plan={p.plan} /></div>)}
      </div>
    </Section>
  )
}

export function WholeLibrary({ lib, rule, enabled, dirty, onFinished }: { lib: ConversionLibrary; rule: ConversionRule; enabled: boolean; dirty: boolean; onFinished: () => void }) {
  const { http } = useSession()
  const runs = useReload(() => listConversionRuns(http, { library: lib.id }))
  const [busy, setBusy] = useState('')
  const list = runs.value?.runs ?? []
  const live = list.find((r) => r.state === 'running' || r.state === 'queued')
  useChanges(['tasks'], runs.reload)
  useEffect(() => { if (!live) onFinished() }, [live?.id]) // eslint-disable-line react-hooks/exhaustive-deps
  const latest = list.find((r) => r !== live)
  const stop = cantStart(enabled, lib, dirty, !!live)
  const run = async (dry: boolean) => {
    if (!dry) {
      const s = list.find((r) => r.dry && r.state === 'done')?.summary
      const after = { keep: t('Old files then move to a hidden folder beside them, until you decide.'), replace: t('Old files are then deleted for good.'), beside: t('Old files stay in use, with a copy written beside each one.') }[lib.output as string] ?? ''
      if (!await ask({
        title: t('Convert {name}?', { name: lib.name }), confirm: t('Start converting'), danger: lib.output === 'replace',
        body: [s ? tn('The last check found {count} file to change.', 'The last check found {count} files to change.', s.convert + s.remux) : t('You haven’t checked this library yet, so there’s no estimate.'), after].filter(Boolean).join(' '),
      })) return
    }
    setBusy(dry ? 'dry' : 'start')
    try { await startConversion(http, lib.id, dry ? { dry, policy: rule.policy, output: rule.output } : { dry }); runs.reload() } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy('') }
  }
  const reasons = { '': '', off: t('Turn library transcoding on first, at the top of this page.'), blocked: lib.blocked ?? t('This library is read-only.'), going: '', dirty: t('Save your changes first: a run does what’s saved.'), unsaved: t('This library has no recipe saved yet. A run does what’s saved.') }
  return (
    <Section id="conversion-whole" title={t('This whole library')} desc={t('A check looks at every file and changes nothing. It’s the way to see what you’d get before you start.')}>
      <div className="srv-actions">
        <Button busy={busy === 'dry'} disabled={!!live} onClick={() => void run(true)}>{t('Check this library')}</Button>
        <Button variant="primary" busy={busy === 'start'} disabled={!!stop} onClick={() => void run(false)}>{t('Start converting')}</Button>
      </div>
      {reasons[stop] && <p className="srv-muted">{reasons[stop]}</p>}
      {!runs.value && (runs.failed ? <LoadFailed what={t('The results')} why={why(runs.failed)} retry={runs.reload} /> : <Spinner />)}
      {live && <p role="status">{t('Working on it.')} {live.words} <Link to="/settings/tasks">{t('Pause or cancel it in Tasks')}</Link> <Button size="sm" variant="ghost" onClick={runs.reload}>{t('Refresh')}</Button></p>}
      {latest && <Result key={latest.id + latest.state} run={latest} heading={latest.dry ? t('Latest check') : latest.auto ? t('Latest automatic conversion') : t('Latest conversion')} />}
      {list.filter((r) => r !== live && r !== latest).length > 0 && (
        <details className="sf-more">
          <summary>{t('Earlier runs')}</summary>
          {list.filter((r) => r !== live && r !== latest).map((r) => (
            <details key={r.id}><summary>{t('{what}, {when}', { what: r.dry ? t('Check') : t('Conversion'), when: date(r.createdAt, { dateStyle: 'medium', timeStyle: 'short' }) })}</summary><Result run={r} /></details>
          ))}
        </details>
      )}
    </Section>
  )
}

const PAGE = 50
function Result({ run, heading }: { run: ConversionRun; heading?: string }) {
  const [open, setOpen] = useState(false)
  const s = run.summary
  return (
    <div>
      {heading && <h3>{heading}</h3>}
      <p>{run.words}</p>
      {run.dry && s.drives.map((d) => (
        <p key={d.folder} className={'set-note ' + (d.enough ? 'ok' : 'bad')}>{d.enough ? t('Enough room') : t('Not enough room')}: {t('{folder}: {free} free, and this may need about {needs} while working.', { folder: d.folder, free: d.free === undefined ? '?' : gb(d.free), needs: gb(d.needs) })}</p>
      ))}
      <Button size="sm" aria-expanded={open} onClick={() => setOpen(!open)}>{open ? t('Hide the files') : t('Show the files')}</Button>
      {open && <Files run={run} />}
    </div>
  )
}

function Files({ run }: { run: ConversionRun }) {
  const { http } = useSession()
  const [state, setState] = useState('')
  const [page, setPage] = useState(0)
  const files = useReload(() => listConversionFiles(http, run.id, { state: state || undefined, limit: PAGE, offset: page * PAGE }))
  useEffect(files.reload, [state, page]) // eslint-disable-line react-hooks/exhaustive-deps
  const words: Record<string, string> = { planned: t('To do'), pending: t('Waiting'), running: t('Converting'), done: t('Done'), skipped: t('Nothing to do'), refused: t('Left alone'), failed: t('Failed'), changed: t('Changed meanwhile'), notworth: t('Not worth it'), postponed: t('Being played'), undone: t('Put back') }
  const filters = run.dry ? ['planned', 'skipped', 'refused'] : ['done', 'failed', 'notworth', 'postponed', 'skipped', 'refused']
  const total = files.value?.total ?? 0
  return (
    <div>
      <Select aria-label={t('Show')} value={state} onChange={(e) => { setState(e.target.value); setPage(0) }} options={[{ value: '', label: t('All') }, ...filters.map((f) => ({ value: f, label: words[f] }))]} />
      {!files.value && (files.failed ? <LoadFailed what={t('This list')} why={why(files.failed)} retry={files.reload} /> : <Spinner />)}
      {files.value && !files.value.files.length && <p className="srv-muted">{t('No files here.')}</p>}
      <ul className="srv-rows">
        {files.value?.files.map((f) => (
          <li key={f.id}>
            <details>
              <summary>{nameOf(f.path)} <span className="set-pill">{words[f.state] ?? f.state}</span></summary>
              <p className="srv-muted srv-path">{f.path}</p>
              {f.message && <p>{f.message}</p>}
              {f.state === 'done' && f.bytesAfter > 0 && <p className="srv-muted">{t('{old} becomes {new}', { old: gb(f.bytesBefore), new: gb(f.bytesAfter) })}</p>}
              {f.plan && <Plan plan={f.plan} />}
            </details>
          </li>
        ))}
      </ul>
      {total > PAGE && (
        <div className="srv-actions">
          <Button size="sm" disabled={page === 0} onClick={() => setPage(page - 1)}>{t('Earlier')}</Button>
          <span className="srv-muted">{t('{from} to {to} of {total}', { from: num(page * PAGE + 1), to: num(Math.min((page + 1) * PAGE, total)), total: num(total) })}</span>
          <Button size="sm" disabled={(page + 1) * PAGE >= total} onClick={() => setPage(page + 1)}>{t('Later')}</Button>
        </div>
      )}
    </div>
  )
}

export function Leftovers({ lib, finished }: { lib: ConversionLibrary; finished: number }) {
  const { http } = useSession()
  const left = useReload(() => listConversionLeftovers(http, { library: lib.id }))
  const [busy, setBusy] = useState('')
  useEffect(left.reload, [finished]) // eslint-disable-line react-hooks/exhaustive-deps
  const files = left.value?.files ?? []
  if (!files.length) return left.failed ? <LoadFailed what={t('Originals and copies')} why={why(left.failed)} retry={left.reload} /> : null
  const act = async (f: ConversionFile, what: 'undo' | 'use' | 'delete') => {
    if (what === 'delete' && !await ask({
      title: f.keptPath ? t('Delete the original for good?') : t('Delete the converted copy?'),
      body: f.keptPath ? t('{file}: it can’t be put back after this.', { file: nameOf(f.path) }) : t('{file}: the original stays as it is, and in use.', { file: nameOf(f.path) }),
      confirm: t('Delete'), danger: true,
    })) return
    setBusy(f.id)
    try {
      await (what === 'undo' ? undoConversion(http, f.id) : what === 'use' ? useConvertedCopy(http, f.id) : deleteConversionLeftover(http, f.id))
      left.reload()
    } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy('') }
  }
  return (
    <Section id="conversion-leftovers" title={t('Originals and copies')} desc={t('Waiting for a decision, {size} in all. Kept originals take up room until you delete them.', { size: gb(left.value!.totalBytes) })}>
      <ul className="srv-rows">
        {files.map((f) => (
          <li key={f.id} className="srv-row">
            <div>
              <b className="srv-path">{nameOf(f.path)}</b>
              <span className="srv-muted">{f.keptPath ? t('Original kept: {before}. The new file is {after}.', { before: gb(f.bytesBefore), after: gb(f.bytesAfter) }) : t('A copy is waiting beside it: {after}, against {before}.', { before: gb(f.bytesBefore), after: gb(f.bytesAfter) })}</span>
            </div>
            <div className="srv-row-actions">
              {f.keptPath
                ? <Button size="sm" busy={busy === f.id} onClick={() => void act(f, 'undo')} aria-label={t('Put the original back: {file}', { file: nameOf(f.path) })}>{t('Put the original back')}</Button>
                : <Button size="sm" busy={busy === f.id} onClick={() => void act(f, 'use')} aria-label={t('Use the copy: {file}', { file: nameOf(f.path) })}>{t('Use the copy')}</Button>}
              <Button size="sm" variant="danger" disabled={busy === f.id} onClick={() => void act(f, 'delete')} aria-label={t('Delete: {file}', { file: nameOf(f.path) })}>{t('Delete')}</Button>
            </div>
          </li>
        ))}
      </ul>
      {files.length >= LIMITS_SHOWN && <p className="srv-muted">{t('The newest {count} are shown.', { count: num(files.length) })}</p>}
    </Section>
  )
}
// The route lists the newest 200.
const LIMITS_SHOWN = 200
