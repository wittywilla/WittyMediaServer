// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Gathers the files that lie beside the media into the server's own, or writes them back out. Runs as a task.
import { useState } from 'react'
import { Link } from 'react-router-dom'
import { num, t, tn } from '../../../i18n'
import { Button } from '../../../ui/Button'
import { Select } from '../../../ui/Field'
import { ask } from '../../../ui/Overlay'
import { convertWittyinfo, getConvertCounts, getConvertReport, getTask, type ConvertReport, type Task } from '../../api/client.generated'
import { useChanges } from '../../events'
import { useReload } from '../../forms'
import { useSession } from '../../session'
import { Bar, LoadFailed, Row, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import './server.css'

export function ConvertLibrary({ saveMetadata }: { saveMetadata: boolean }) {
  const { http } = useSession()
  const counts = useReload(() => getConvertCounts(http))
  const [direction, setDirection] = useState('gather')
  const [subtitles, setSubtitles] = useState(false)
  const [previews, setPreviews] = useState(false)
  const [unsurePreviews, setUnsurePreviews] = useState(false)
  const [retire, setRetire] = useState(false)
  const [task, setTask] = useState<Task | null>(null)
  const [report, setReport] = useState<ConvertReport | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  useChanges(['tasks'], () => {
    if (!task || task.state !== 'running') return
    getTask(http, task.id).then((now) => {
      setTask(now)
      if (now.state === 'done') { getConvertReport(http, { task: now.id }).then(setReport, () => {}); counts.reload() }
    }, () => {})
  })
  const c = counts.value
  const spread = direction === 'spread'
  const blocked = spread && (!saveMetadata || !c?.canWrite)
  const start = async () => {
    if (retire && !await ask({ title: t('Rename the old files?'), body: t('What is converted from is renamed to end in .bak. Other apps then stop reading it.') + (!spread && previews ? ' ' + t('Jellyfin then has no seek previews for these videos, and makes them again if it is set to.') : ''), confirm: t('Convert') })) return
    setBusy(true); setError(''); setReport(null)
    try {
      const started = await convertWittyinfo(http, { direction, subtitles, retire, ...(!spread && previews && { previews, unsurePreviews }) })
      setTask(await getTask(http, started.task))
    } catch (e) { setError(why(e)) } finally { setBusy(false) }
  }
  return (
    <Section id="metadata-convert" title={t('Convert a library')} desc={t('Gather NFO files, posters and lyrics into .wittyinfo and .wittyaudio files, or write them back out as the usual files.')}>
      {!c ? (counts.failed ? <LoadFailed what={t('Convert a library')} why={why(counts.failed)} retry={counts.reload} /> : <Spinner />) : (
        <>
          <p className="srv-muted">{t('Movies and episodes: {titles}, with NFO files: {nfo}, with pictures: {art}. Shows: {shows}. Songs: {songs}, albums: {albums}.', { titles: num(c.counts.titles), nfo: num(c.counts.withNfo), art: num(c.counts.withArt), shows: num(c.counts.shows), songs: num(c.counts.songs), albums: num(c.counts.albums) })}</p>
          <Row label={t('Which way')}>
            <Select value={direction} onChange={(e) => setDirection(e.target.value)} options={[{ value: 'gather', label: t('Into .wittyinfo and .wittyaudio files') }, { value: 'spread', label: t('Back out into the usual files') }]} />
          </Row>
          <label className="srv-check"><input type="checkbox" checked={subtitles} onChange={(e) => setSubtitles(e.target.checked)} /><span>{t('Include subtitles')}</span></label>
          {!spread && c.counts.withPreviews > 0 && (
            <>
              <label className="srv-check"><input type="checkbox" checked={previews} disabled={!saveMetadata} onChange={(e) => setPreviews(e.target.checked)} /><span>{tn('Copy Jellyfin’s seek previews (trickplay): {count} video has them', 'Copy Jellyfin’s seek previews (trickplay): {count} videos have them', c.counts.withPreviews)}</span></label>
              <p className="srv-muted">{saveMetadata ? t('The pictures are copied as they are, so they take the same room again. The player doesn’t show them yet.') : t('Copying seek previews needs saving next to your media to be on.')}</p>
              {previews && <label className="srv-check"><input type="checkbox" checked={unsurePreviews} onChange={(e) => setUnsurePreviews(e.target.checked)} /><span>{t('Also copy the ones that can’t be matched with the video. Jellyfin’s own then always stay.')}</span></label>}
            </>
          )}
          <label className="srv-check"><input type="checkbox" checked={retire} onChange={(e) => setRetire(e.target.checked)} /><span>{t('Rename what was converted from to .bak')}</span></label>
          {blocked && <p className="srv-muted">{t('Writing the usual files needs saving next to your media to be on, and folders the server may write to.')}</p>}
          <div className="srv-actions">
            <Button busy={busy} disabled={blocked || task?.state === 'running'} onClick={() => void start()}>{t('Convert')}</Button>
            {task && <Link to="/settings/tasks">{t('See it in Tasks')}</Link>}
          </div>
          {task?.state === 'running' && <Bar label={task.title} value={task.percent} />}
          <p role="status">
            {report ? t('{titles} titles, {shows} shows, {albums} albums and {songs} songs converted. {failed} failed, {retired} old files renamed.', { titles: num(report.titlesConverted), shows: num(report.showsConverted), albums: num(report.albumsConverted), songs: num(report.songsConverted), failed: num(report.failed), retired: num(report.retired) }) : task && task.state !== 'running' ? task.detail ?? '' : ''}
          </p>
          {report && report.previews + report.previewsLeft > 0 && <p>{tn('Seek previews copied for {count} video.', 'Seek previews copied for {count} videos.', report.previews)}{report.previewsLeft > 0 && ' ' + tn('{count} video has something that stayed as it was:', '{count} videos have something that stayed as it was:', report.previewsLeft)}</p>}
          {report && report.left.length > 0 && <ul className="srv-muted">{report.left.map((l, i) => <li key={i}><b><bdi>{l.title}</bdi></b> <bdi>{l.why}</bdi></li>)}</ul>}
          {error && <p className="set-note bad" role="alert">{error}</p>}
        </>
      )}
    </Section>
  )
}
