// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// One plain text file per title in a folder of the server's own, to fix by hand. Nothing changes until it is applied,
// and what it would change is shown first. Everything from a file is shown as text.
import { useEffect, useRef, useState } from 'react'
import { num, t, tn } from '../../../i18n'
import { Button } from '../../../ui/Button'
import { ask } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import { applyMetadataFolder, exportMetadataFolder, getMetadataFolder, previewMetadataFolder, undoMetaBatch, type MetaApplied, type MetaFileChange, type MetaPreview, type MetaProblem } from '../../api/client.generated'
import { useReload } from '../../forms'
import { useSession } from '../../session'
import { Bar, LoadFailed, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import './server.css'

function Problems({ list }: { list: MetaProblem[] }) {
  if (!list.length) return null
  return (
    <ul className="srv-list">
      {list.map((p, i) => (
        <li key={i} className={'set-note ' + (p.severity === 'error' ? 'bad' : '')}>
          <b>{p.severity === 'error' ? t('Problem') : t('Note')}</b> <span className="srv-path">{p.file}</span>{p.line ? ' ' + t('line {line}', { line: p.line }) : ''}: {p.message}
        </li>
      ))}
    </ul>
  )
}

function Changes({ list }: { list: MetaFileChange[] }) {
  return (
    <ul className="srv-rows">
      {list.map((c) => (
        <li key={c.file} className="srv-row">
          <div>
            <b>{c.name || c.file}</b><span className="srv-muted srv-path">{c.file}</span>
            <dl>
              {c.fields.map((f) => (
                <div key={f.field}><dt>{f.label}</dt><dd>{t('{old} becomes {new}', { old: f.old || t('Nothing'), new: f.new || t('Nothing') })}</dd></div>
              ))}
            </dl>
          </div>
        </li>
      ))}
    </ul>
  )
}

export function MetadataFolderSection() {
  const { http } = useSession()
  const { value: info, failed, reload } = useReload(() => getMetadataFolder(http))
  const [preview, setPreview] = useState<MetaPreview | null>(null)
  const [applied, setApplied] = useState<MetaApplied | null>(null)
  const [undone, setUndone] = useState(false)
  const [busy, setBusy] = useState('')
  const [error, setError] = useState('')
  const results = useRef<HTMLDivElement>(null)
  const running = !!info?.job.running
  // Asks only while an export runs and someone can see the answer.
  useEffect(() => {
    if (!running) return
    const timer = window.setInterval(() => { if (!document.hidden) reload() }, 2000)
    return () => window.clearInterval(timer)
  }, [running, reload])
  useEffect(() => { if (preview || applied) results.current?.focus() }, [preview, applied])

  const run = async (what: string, work: () => Promise<void>) => {
    setBusy(what); setError('')
    try { await work() } catch (e) { setError(why(e)) } finally { setBusy('') }
  }
  const exportAll = () => run('export', async () => { setPreview(null); setApplied(null); await exportMetadataFolder(http, {}); reload() })
  const check = () => run('check', async () => { setApplied(null); setUndone(false); setPreview(await previewMetadataFolder(http)) })
  const apply = () => run('apply', async () => { const r = await applyMetadataFolder(http); setApplied(r); setPreview(null); reload() })
  const undo = async () => {
    if (!applied?.batch || !await ask({ title: t('Undo those changes?'), confirm: t('Undo') })) return
    void run('undo', async () => { await undoMetaBatch(http, { batch: applied.batch }); setUndone(true); toast(t('Those changes are undone')) })
  }

  return (
    <Section id="metadata-folder" title={t('Metadata folder')} desc={t('Fix what the server knows about a title with any text editor: one plain file for each, in a folder of its own. Export never writes over a file you have edited and not applied.')}>
      {!info ? (failed ? <LoadFailed what={t('Metadata folder')} why={why(failed)} retry={reload} /> : <Spinner />) : (
        <>
          <p>{t('Where it is on the server')}<span className="srv-muted srv-path">{info.path}</span></p>
          <p role="status">{info.files || info.pictures ? [tn('{count} file for titles', '{count} files for titles', info.files), tn('{count} picture', '{count} pictures', info.pictures)].join(', ') : t('Empty so far. Export to fill it.')}</p>
          {running && <><p role="status">{t('Writing files: {done} of {total}', { done: num(info.job.done), total: num(info.job.total) })}</p><Bar label={t('How far along the export is')} value={info.job.total ? (100 * info.job.done) / info.job.total : undefined} /></>}
          {!running && info.job.error && <p className="set-note bad" role="alert">{info.job.error}</p>}
          {!running && info.job.result && (
            <>
              <p>{tn('{count} file written', '{count} files written', info.job.result.written)}, {t('{count} already up to date.', { count: num(info.job.result.unchanged) })} {info.job.result.kept > 0 && tn('{count} file kept, with edits you haven’t applied.', '{count} files kept, with edits you haven’t applied.', info.job.result.kept)}</p>
              <Problems list={info.job.result.problems} />
            </>
          )}
          <div className="srv-actions">
            <Button busy={busy === 'export' || running} onClick={() => void exportAll()}>{info.files ? t('Export again') : t('Export the files')}</Button>
            <Button variant="primary" busy={busy === 'check'} disabled={running || busy === 'apply'} onClick={() => void check()}>{t('Check what would change')}</Button>
          </div>
          {info.layout.length > 0 && <details><summary>{t('What’s in the folder')}</summary><pre className="srv-pre" tabIndex={0}>{info.layout.join('\n')}</pre></details>}
          {error && <p className="set-note bad" role="alert">{error}</p>}
          <div ref={results} tabIndex={-1}>
            {preview && (
              <>
                <p role="status">{preview.total ? tn('{count} title would change.', '{count} titles would change.', preview.total) : t('Nothing would change.')}</p>
                <Problems list={preview.problems} />
                <Changes list={preview.changes} />
                {!preview.listed && <p className="srv-muted">{t('The first {count} are shown here. Applying does them all.', { count: num(preview.changes.length) })}</p>}
                {preview.total > 0 && <div className="srv-actions"><Button variant="primary" busy={busy === 'apply'} onClick={() => void apply()}>{tn('Apply to {count} title', 'Apply to {count} titles', preview.total)}</Button></div>}
              </>
            )}
            {applied && (
              <>
                <p role="status">{undone ? t('Those changes are undone') : tn('{count} title changed', '{count} titles changed', applied.applied)}{applied.skipped > 0 && <> {tn('{count} file left out.', '{count} files left out.', applied.skipped)}</>}</p>
                <Problems list={applied.problems} />
                {!undone && <Changes list={applied.changes} />}
                {!undone && applied.batch && applied.applied > 0 && <Button size="sm" busy={busy === 'undo'} onClick={() => void undo()}>{t('Undo all of it')}</Button>}
              </>
            )}
          </div>
        </>
      )}
    </Section>
  )
}
