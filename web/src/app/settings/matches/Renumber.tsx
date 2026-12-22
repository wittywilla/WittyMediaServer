// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A show's files beside the numbers they have. A season, or all of them, can be moved on or back by a number, and any
// file given its own; the numbers are then the person's, and a scan keeps them.

import { useState } from 'react'
import { t, tn } from '../../../i18n'
import { Button } from '../../../ui/Button'
import { Field, Input, Select } from '../../../ui/Field'
import { Dialog } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import { getEpisodeMap, remapEpisodes, type EpisodeRow, type QueueRow } from '../../api/client.generated'
import { useReload } from '../../forms'
import { useSession } from '../../session'
import { LoadFailed, Spinner } from '../../ui/parts'
import { why } from '../../words'
import { renumbered, seasonsOf, shifted } from './logic'

const whole = (typed: string): number | undefined => { const n = Number(typed); return typed.trim() !== '' && Number.isInteger(n) && n >= 0 ? n : undefined }
const seasonName = (s: number) => (s < 0 ? t('No season') : t('Season {n}', { n: s }))

export function Renumber({ show, close, saved }: { show: Pick<QueueRow, 'id' | 'title'>; close: () => void; saved: () => void }) {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => getEpisodeMap(http, 'show', show.id))
  const [now, setNow] = useState<EpisodeRow[] | null>(null)
  const [season, setSeason] = useState('')
  const [by, setBy] = useState('1')
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState('')
  const was = value?.rows
  const rows = now ?? was
  const changes = was && rows ? renumbered(was, rows) : []
  const only = season === '' ? null : Number(season)
  const move = () => { const n = Number(by); if (rows && Number.isInteger(n) && n) setNow(shifted(rows, only, n)) }
  const set = (id: string, part: 'season' | 'episode', typed: string) => rows && setNow(rows.map((r) => (r.id === id ? { ...r, [part]: whole(typed) } : r)))
  const save = async () => {
    if (busy || !changes.length) return
    setBusy(true); setFailure('')
    try {
      const { changed } = await remapEpisodes(http, 'show', show.id, { episodes: changes })
      toast(tn('{count} episode renumbered', '{count} episodes renumbered', changed))
      saved(); close()
    } catch (e) { setFailure(why(e)); setBusy(false) }
  }
  return (
    <Dialog title={t('Renumber {title}', { title: show.title })} size="wide" onClose={close}
      actions={<><Button onClick={close}>{t('Cancel')}</Button><Button variant="primary" busy={busy} disabled={!changes.length} onClick={() => void save()}>{t('Save the numbers')}</Button></>}>
      {failed && !rows ? <LoadFailed what={t('The episodes')} why={why(failed)} retry={reload} />
        : !rows ? <Spinner />
        : rows.length === 0 ? <p className="mx-hint">{t('This show has no files.')}</p>
        : (
          <>
            {value?.note && <p className="mx-hint">{value.note}</p>}
            <div className="mx-form">
              <Field label={t('Which season')}>
                <Select value={season} onChange={(e) => setSeason(e.target.value)} options={[{ value: '', label: t('Every season') }, ...seasonsOf(rows).map((s) => ({ value: String(s), label: seasonName(s) }))]} />
              </Field>
              <Field label={t('Move its episodes by')} hint={t('A number below zero moves them back.')}>
                <Input type="number" value={by} onChange={(e) => setBy(e.target.value)} step={1} />
              </Field>
              <Button onClick={move}>{t('Move')}</Button>
            </div>
            <div className="ui-table-wrap">
              <table className="ui-table mx-eps">
                <caption className="sr-only">{t('The files of {title} and their numbers', { title: show.title })}</caption>
                <thead><tr><th scope="col">{t('File')}</th><th scope="col">{t('Season')}</th><th scope="col">{t('Episode')}</th><th scope="col">{t('What its source calls that number')}</th></tr></thead>
                <tbody>
                  {rows.filter((r) => only === null || (r.season ?? -1) === only).map((r) => (
                    <tr key={r.id}>
                      <th scope="row"><span className="mx-file" dir="ltr">{r.file}</span></th>
                      <td><Input inputSize="sm" type="number" min={0} step={1} value={r.season ?? ''} aria-label={t('Season of {file}', { file: r.file })} onChange={(e) => set(r.id, 'season', e.target.value)} /></td>
                      <td><Input inputSize="sm" type="number" min={0} step={1} value={r.episode ?? ''} aria-label={t('Episode of {file}', { file: r.file })} onChange={(e) => set(r.id, 'episode', e.target.value)} /></td>
                      <td><bdi>{r.known || ''}</bdi></td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
            {failure && <div className="error" role="alert">{failure}</div>}
          </>
        )}
    </Dialog>
  )
}
