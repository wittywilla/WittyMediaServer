// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Choosing the right match (WEB-662): search the sources, see what would change field by field, choose; or take the
// match away. Used inside Edit details, and on its own as MatchDialog.

import { useState, type FormEvent } from 'react'
import { t, tn } from '../../i18n'
import { Button } from '../../ui/Button'
import { Input } from '../../ui/Field'
import { ask, Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import {
  getTitleEditor, matchTitle, previewTitleMatch, refreshTitle, searchTitleMatches, unmatchTitle,
  type MatchCandidate, type MatchPreview, type MatchSearchResult, type TitleEditor,
} from '../api/client.generated'
import { useReload } from '../forms'
import { useSession } from '../session'
import { why } from '../words'
import { AdminOnly, picture, undoBatches, useTitleTarget, Waiting, type Title, type TitleProps } from './common'
import { PreviewTable } from './PreviewTable'
import { Note } from './Note'

export const confidence = (n: number) => (n >= 90 ? t('Very likely') : n >= 70 ? t('Likely') : t('Not sure'))

export function MatchDialog(props: TitleProps) {
  return <AdminOnly heading={t('Choose the match')} close={props.close}><Alone {...props} /></AdminOnly>
}

function Alone({ itemId, close, onChanged }: TitleProps) {
  const target = useTitleTarget(itemId)
  if (!target.title) return <Waiting heading={t('Choose the match')} failed={target.failed} retry={target.retry} close={close} />
  return <Body title={target.title} close={close} onChanged={onChanged} />
}

function Body({ title, close, onChanged }: { title: Title; close: () => void; onChanged?: () => void }) {
  const { http } = useSession()
  const { value, failed, reload, set } = useReload(() => getTitleEditor(http, title.target, title.id))
  if (!value) return <Waiting heading={t('Choose the match')} failed={failed} retry={reload} close={close} />
  return (
    <Dialog title={t('Choose the match')} description={value.name} size="wide" onClose={close}
      actions={<Button variant="primary" onClick={close}>{t('Done')}</Button>}>
      <MatchPanel title={title} editor={value} onApplied={(e, batch) => {
        set(e); onChanged?.()
        if (batch) toast(t('Match changed.'), { action: { label: t('Undo'), run: () => void undoBatches(http, batch, () => { reload(); onChanged?.() }) } })
      }} />
    </Dialog>
  )
}

export function MatchPanel({ title, editor, onApplied }: { title: Title; editor: TitleEditor; onApplied: (e: TitleEditor, batch: string) => void }) {
  const { http } = useSession()
  const [query, setQuery] = useState('')
  const [found, setFound] = useState<MatchSearchResult | null>(null)
  const [preview, setPreview] = useState<MatchPreview | null>(null)
  const [picked, setPicked] = useState<Set<string>>(new Set())
  // The preview is of the match it already has, not of another entry.
  const [again, setAgain] = useState(false)
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState('')
  const m = editor.matching
  const run = async (what: () => Promise<void>) => {
    setBusy(true); setErr('')
    try { await what() } catch (e) { setErr(why(e)) } finally { setBusy(false) }
  }
  const search = (e: FormEvent) => {
    e.preventDefault()
    void run(async () => { setPreview(null); setFound(await searchTitleMatches(http, title.target, title.id, { query: query.trim() })) })
  }
  const choose = (c: { source?: string; id?: string }) => run(async () => {
    const p = await previewTitleMatch(http, title.target, title.id, { source: c.source, id: c.id })
    setPreview(p)
    setAgain(!c.id)
    setPicked(new Set(p.changes.filter((x) => x.apply).map((x) => x.field)))
  })
  const apply = () => run(async () => {
    if (!preview || (!again && !preview.source)) return
    const r = again
      ? await refreshTitle(http, title.target, title.id, preview.changes.length ? { fields: [...picked] } : {})
      : await matchTitle(http, title.target, title.id, { source: preview.source!, id: preview.id, fields: [...picked] })
    setPreview(null); setFound(null)
    onApplied(r.editor, r.batch)
  })
  const unmatch = async () => {
    if (!await ask({ title: t('Remove this match?'), body: t('Everything {source} gave is taken away from {title}, and it is named after its file again. What you typed stays. Nothing is looked up for it until you choose a match.', { source: m.sourceLabel ?? '', title: editor.name }), confirm: t('Remove the match'), cancel: t('Keep it'), danger: true })) return
    await run(async () => { const r = await unmatchTitle(http, title.target, title.id); onApplied(r.editor, r.batch) })
  }
  const results: MatchCandidate[] = found ? found.results : m.suggestions
  return (
    <section className="te-section" aria-label={t('Match')}>
      <h3>{t('Match')}</h3>
      {m.source ? (
        <p className="te-row">
          <span>{m.url ? <a href={m.url} target="_blank" rel="noreferrer noopener">{t('Matched with {title}', { title: m.sourceLabel ?? m.source })}</a> : t('Matched with {title}', { title: m.sourceLabel ?? m.source })}</span>
          <span className="muted">{m.mode === 'manual' ? t('Chosen by you') : confidence(m.confidence)}</span>
          <Button size="sm" variant="ghost" disabled={busy} onClick={() => void choose({})}>{t('Check for changes')}</Button>
          <Button size="sm" variant="ghost" disabled={busy} onClick={() => void unmatch()}>{t('Remove this match')}</Button>
        </p>
      ) : (
        <p className="muted">{m.mode === 'none' ? t('You said this has no match. Choosing one below changes that.') : t('Nothing is matched yet. Search and choose the right title.')}</p>
      )}
      <form className="te-row" onSubmit={search}>
        <Input aria-label={t('Search for the right title, or paste an id or address')} placeholder={editor.name} maxLength={500} value={query} onChange={(e) => setQuery(e.target.value)} />
        <Button type="submit" busy={busy}>{t('Search')}</Button>
      </form>
      {err && <p className="error" role="alert">{err}</p>}
      {preview ? (
        <PreviewTable preview={preview} picked={picked} setPicked={setPicked} busy={busy}
          apply={(again ? preview.changes.length > 0 && picked.size > 0 : !!preview.source) ? () => void apply() : undefined} applyLabel={again ? t('Update it') : t('Use this match')} back={() => setPreview(null)} />
      ) : <>
        {found && <p role="status">{results.length ? tn('{count} result, most likely first', '{count} results, most likely first', results.length) : t('Nothing found')}</p>}
        {found?.warnings.map((w) => <p key={w} className="muted">{w}</p>)}
        {results.length > 0 && (
          <ul className="te-list te-pick">
            {results.map((c) => (
              <li key={c.source + c.id}>
                {c.poster && <img className="te-thumb" src={picture(c.poster)} alt="" loading="lazy" />}
                <div className="te-grow">
                  <b><bdi>{c.title}</bdi></b> <span className="muted">{[c.year, c.kind === 'show' ? t('Show') : t('Movie'), c.source].filter(Boolean).join(' · ')}</span>
                  <div>{confidence(c.score)} <span className="muted">{t('{value} out of 100', { value: c.score })}</span></div>
                  {c.overview && <p className="muted">{c.overview}</p>}
                  {c.reasons.length > 0 && <details><summary>{t('Why this match')}</summary><ul>{c.reasons.map((r) => <li key={r}>{r}</li>)}</ul></details>}
                </div>
                <Button size="sm" disabled={busy} onClick={() => void choose(c)} aria-label={t('See what choosing {title} would change', { title: c.title })}>{t('Choose')}</Button>
              </li>
            ))}
          </ul>
        )}
        {results.length > 0 && <Note kind="webResults" />}
      </>}
    </section>
  )
}
