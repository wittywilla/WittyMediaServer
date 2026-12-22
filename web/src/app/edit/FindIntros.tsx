// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Find intros and credits (WEB-653): the server compares a show's episodes by ear, as a task. This starts it, for every
// season or one, and shows how far it has got. Closing the dialog doesn't stop it.

import { useState } from 'react'
import { t, tn } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input } from '../../ui/Field'
import { Dialog } from '../../ui/Overlay'
import { cancelTask, detectIntros, listTasks, type IntroStarted, type Task } from '../api/client.generated'
import { useChanges } from '../events'
import { useReload } from '../forms'
import { useSession } from '../session'
import { Bar } from '../ui/parts'
import { why } from '../words'
import { AdminOnly, useTitleTarget, Waiting, type TitleProps } from './common'

export function FindIntros(props: TitleProps) {
  return <AdminOnly heading={t('Find intros and credits')} close={props.close}><Loaded {...props} /></AdminOnly>
}

function Loaded({ itemId, close }: TitleProps) {
  const target = useTitleTarget(itemId)
  if (!target.title) return <Waiting heading={t('Find intros and credits')} failed={target.failed} retry={target.retry} close={close} />
  if (target.title.target !== 'show') return <Waiting heading={t('Find intros and credits')} failed={new Error()} close={close} />
  return <Run showId={target.title.id} name={target.title.name} close={close} />
}

const going = (x: Task) => x.state === 'running' || x.state === 'paused'

function Run({ showId, name, close }: { showId: string; name: string; close: () => void }) {
  const { http } = useSession()
  const [season, setSeason] = useState('')
  const [started, setStarted] = useState<IntroStarted | null>(null)
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState('')
  const { value, reload } = useReload(() => listTasks(http))
  useChanges(['tasks'], reload)
  // One run at a time on the whole server.
  const intros = value?.tasks.filter((x) => /intro/i.test(x.kind)) ?? []
  const task = intros.find(going) ?? intros[0]
  const running = !!task && going(task)
  const start = async () => {
    setBusy(true); setErr('')
    try { setStarted(await detectIntros(http, showId, season.trim() ? { season: Number(season) } : {})); reload() } catch (e) { setErr(why(e)) } finally { setBusy(false) }
  }
  const stop = async () => { if (task) try { await cancelTask(http, task.id); reload() } catch (e) { setErr(why(e)) } }
  const bad = season.trim() !== '' && !/^\d{1,5}$/.test(season.trim())
  return (
    <Dialog title={t('Find intros and credits')} description={name} onClose={close}
      actions={<>
        {running && <Button variant="ghost" onClick={() => void stop()}>{t('Stop')}</Button>}
        {!started && !running ? <><Button variant="ghost" onClick={close}>{t('Cancel')}</Button><Button variant="primary" busy={busy} disabled={bad} onClick={() => void start()}>{t('Start')}</Button></>
          : <Button variant="primary" onClick={close}>{t('Close')}</Button>}
      </>}>
      <div className="te-stack">
        {!started && !running && <>
          <p>{t('The server listens to the start and end of each episode and marks the stretch a season’s episodes share: the title music as the intro, and the same at the end as the credits. It takes a while and runs in the background.')}</p>
          <Field label={t('Season number')} hint={t('Leave empty for every season.')} error={bad ? t('Type a whole number.') : undefined}><Input inputMode="numeric" value={season} onChange={(e) => setSeason(e.target.value)} /></Field>
          <p className="muted">{t('What it finds is trusted less than a file’s chapters and anything you set by hand, so those stay as they are.')}</p>
        </>}
        {started && <p role="status">{tn('Started on {count} episode.', 'Started on {count} episodes.', started.episodes)}</p>}
        {task && running && <><Bar label={task.title} value={task.percent} /><p role="status"><bdi>{task.detail || task.title}</bdi></p></>}
        {task && started && !running && <p role="status"><bdi>{task.detail || task.title}</bdi></p>}
        {err && <p className="error" role="alert">{err}</p>}
      </div>
    </Dialog>
  )
}
