// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What in the libraries needs a look, with a fix for each where there is one. Nothing here renames, moves or deletes a
// media file.
import { useState } from 'react'
import { Link } from 'react-router-dom'
import { date, num, t, tn } from '../../../i18n'
import { Button, LinkButton } from '../../../ui/Button'
import { Select } from '../../../ui/Field'
import { ask } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import {
  fixLibraryHealth, getLibraryHealth, leaveTitle, listLibraries, refreshTitle, startHealthCheck, startScan, startSuggesting, stopHealthCheck,
  type HealthRow, type HealthSection, type LibraryHealth as Health,
} from '../../api/client.generated'
import { useChanges } from '../../events'
import { useReload } from '../../forms'
import { useSession } from '../../session'
import { LoadFailed, PageHead, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import { useHashTarget } from '../form'
import { HEALTH_SECTIONS } from './health.fields'
import { fixBody } from './healthModel'
import './server.css'

const FIX = (): Record<string, string> => ({
  scan: t('Scan again'), forget: t('Forget'), match: t('Choose the match'), leave: t('Leave it unmatched'), versions: t('Keep as versions'),
  open: t('Edit'), rules: t('Naming rules'), refresh: t('Fetch again'), probe: t('Read it again'), setaside: t('It’s fine'), update: t('Update'), allow: t('Allow'),
})
const size = (n: number) => (n >= 1 << 30 ? t('{n} GB', { n: num(n / (1 << 30), { maximumFractionDigits: 1 }) }) : n >= 1 << 20 ? t('{n} MB', { n: num(Math.round(n / (1 << 20))) }) : '')
// A module's row opens that module's page, where its update is; a library's (its module is gone) the libraries.
const pageOf = (r: HealthRow) => (r.target === 'module' ? '/settings/modules/' + encodeURIComponent(r.id)
  : r.target === 'library' ? '/settings/libraries' : `/${r.target === 'show' ? 'show' : 'item'}/${encodeURIComponent(r.id)}`)

export function LibraryHealth() {
  const { http } = useSession()
  const [library, setLibrary] = useState('')
  // Sections asked for in full, each up to 500 rows.
  const [full, setFull] = useState<Record<string, boolean>>({})
  const [busy, setBusy] = useState('')
  const libraries = useReload(() => listLibraries(http))
  const load = async (): Promise<Health & { for: string }> => {
    const q = library || undefined
    const view = await getLibraryHealth(http, { library: q })
    const sections = await Promise.all(view.sections.map(async (s): Promise<HealthSection> => (full[s.id] ? (await getLibraryHealth(http, { library: q, section: s.id, limit: 500 })).sections[0] ?? s : s)))
    return { ...view, sections, for: library }
  }
  const health = useReload(load)
  const view = health.value
  useChanges(['libraries', 'items', 'tasks'], health.reload)
  useHashTarget(!!view)

  const names = new Map((libraries.value?.libraries ?? []).map((l) => [l.id, l.name]))
  const run = async (key: string, work: () => Promise<unknown>, done?: string) => {
    setBusy(key)
    try { await work(); if (done) toast(done) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(''); health.reload() }
  }
  const choose = (v: string) => { setLibrary(v); setFull({}); window.setTimeout(health.reload) }
  const showAll = (id: string) => { setFull((f) => ({ ...f, [id]: true })); window.setTimeout(health.reload) }

  const fix = async (what: string, row: HealthRow) => {
    const key = row.key + what
    if (what === 'scan') return run(key, () => startScan(http, row.libraryId, {}), t('Scanning. Tasks shows how it’s going.'))
    if (what === 'leave') return run(key, () => leaveTitle(http, row.target, row.id, { keep: false }), t('{title} is left with no match', { title: row.title }))
    if (what === 'refresh') return run(key, () => refreshTitle(http, row.target, row.id, {}), t('Fetched {title} again', { title: row.title }))
    const body = fixBody(what, row)
    if (!body) return
    if (what === 'forget' && !await ask({
      title: t('Forget {title}?', { title: row.title }),
      body: t('Its file has gone. Forgetting takes it off the server with everything known about it, and everyone’s progress on it. If the file comes back, a scan adds it again as new.'),
      confirm: t('Forget it'), danger: true,
    })) return
    return run(key, () => fixLibraryHealth(http, body), what === 'forget' ? t('{title} was forgotten', { title: row.title }) : undefined)
  }

  const head = <PageHead title={t('Library health')} desc={t('What in your libraries needs a look, with a fix for each where there is one. Nothing here renames, moves or deletes a media file.')} />
  if (!view) return <>{head}{health.failed ? <LoadFailed what={t('Library health')} why={why(health.failed)} retry={health.reload} /> : <Spinner />}</>
  const total = view.sections.reduce((n, s) => n + s.count, 0)
  return (
    <>
      {head}
      <div className="srv-actions">
        <Select aria-label={t('Library')} value={library} onChange={(e) => choose(e.target.value)}
          options={[{ value: '', label: t('All libraries') }, ...(libraries.value?.libraries ?? []).map((l) => ({ value: l.id, label: l.name }))]} />
        <LinkButton to="/settings/matches">{t('Fix matches')}</LinkButton>
        <LinkButton to="/settings/repair">{t('Repair')}</LinkButton>
      </div>
      {health.failed != null && <p className="set-note bad" role="alert">{why(health.failed)}</p>}
      {view.scanning.length > 0 && <p className="srv-muted">{t('A scan is running, so its library’s numbers will change as it goes.')}</p>}
      <p role="status">
        {total === 0 ? t('Nothing needs a look.') : tn('{count} thing needs a look.', '{count} things need a look.', total)}
        {view.setAside > 0 && <> {tn('{count} set aside as fine.', '{count} set aside as fine.', view.setAside)} <Button size="sm" variant="ghost" onClick={() => void run('back', () => fixLibraryHealth(http, { action: 'bringback' }))}>{t('Bring them back')}</Button></>}
      </p>
      {view.sections.map((s) => {
        const w = HEALTH_SECTIONS[s.id]
        const actions = s.id === 'unmatched' && s.count > 0
          ? <Button size="sm" busy={busy === 'match'} onClick={() => void run('match', () => startSuggesting(http, { library: library || undefined }), t('Looking for matches. Fix matches shows the suggestions as they come.'))}>{t('Look for matches for all')}</Button>
          : s.id === 'nfo'
            ? view.check.running
              ? <Button size="sm" onClick={() => void run('stop', () => stopHealthCheck(http))}>{t('Stop')}</Button>
              : <Button size="sm" busy={busy === 'check'} onClick={() => void run('check', () => startHealthCheck(http, { library: library || undefined }))}>{s.checked ? t('Check again') : t('Check NFO files')}</Button>
            : undefined
        return (
          <Section key={s.id} id={'health-' + s.id} title={w?.title() ?? s.id} desc={w?.desc()} actions={actions}>
            {s.id === 'nfo' && <p className="srv-muted" role="status">{view.check.running ? t('Checking…') : s.checked ? t('Checked {when}.', { when: date(s.checked, { dateStyle: 'medium', timeStyle: 'short' }) }) : t('Not checked yet.')}</p>}
            {s.id === 'nfo' && !s.checked ? null : s.count === 0 ? <p className="srv-muted">{w?.none()}</p> : (
              <ul className="srv-rows">
                {s.rows.map((r) => <Row key={r.key} row={r} section={s.id} busy={busy} library={names.get(r.libraryId) ?? ''} onFix={(f) => void fix(f, r)} />)}
              </ul>
            )}
            {s.count > s.rows.length && (full[s.id]
              ? <p className="srv-muted">{t('The first {count} are shown.', { count: num(s.rows.length) })}</p>
              : <Button size="sm" onClick={() => showAll(s.id)}>{t('Show all {count}', { count: num(s.count) })}</Button>)}
          </Section>
        )
      })}
    </>
  )
}

function Row({ row, section, busy, library, onFix }: { row: HealthRow; section: string; busy: string; library: string; onFix: (fix: string) => void }) {
  const words = FIX()
  return (
    <li className="srv-row">
      <div>
        <b><Link to={pageOf(row)}>{row.title}{row.year ? ` (${row.year})` : ''}</Link></b>
        <span className="srv-muted">{[library, row.detail].filter(Boolean).join(' · ')}</span>
        {row.path && <span className="srv-muted srv-path">{row.path}</span>}
        {row.members.length > 0 && (
          <ul className="srv-list">
            {row.members.map((m, i) => (
              <li key={m.id}>
                <span className="srv-path">{m.path}</span>
                <span className="srv-muted">{[m.height ? m.height + 'p' : '', size(m.size), i === 0 && section === 'duplicates' && row.fixes.includes('versions') ? t('kept as the main copy') : ''].filter(Boolean).join(' · ')}</span>
              </li>
            ))}
          </ul>
        )}
      </div>
      <div className="srv-row-actions">
        {row.fixes.map((f) => {
          const label = f === 'open' && row.target === 'module' ? t('Open') : f === 'open' && section === 'ratings' ? t('Set a rating') : words[f]
          if (!label) return null
          const named = t('{action}: {title}', { action: label, title: row.title })
          if (f === 'open' || f === 'update') return <LinkButton key={f} size="sm" to={pageOf(row)} aria-label={named}>{label}</LinkButton>
          if (f === 'match' || f === 'rules') return <LinkButton key={f} size="sm" to="/settings/matches" aria-label={named}>{label}</LinkButton>
          return <Button key={f} size="sm" variant={f === 'setaside' ? 'ghost' : f === 'forget' ? 'danger' : undefined} busy={busy === row.key + f} onClick={() => onFix(f)} aria-label={named}>{label}</Button>
        })}
      </div>
    </li>
  )
}
