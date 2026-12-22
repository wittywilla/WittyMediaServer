// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState } from 'react'
import { date, t, tx } from '../../i18n'
import { Button } from '../../ui/Button'
import { toast } from '../../ui/Toast'
import { cancelTask, listModuleJobs, listTasks, pauseTask, resumeTask, retryTask, startModuleJob, startTask, type ModuleJob, type Task, type TaskState } from '../api/client.generated'
import { useChanges } from '../events'
import { useReload } from '../forms'
import { useSession } from '../session'
import { Bar, LoadFailed, PageHead, Row, Section, Spinner } from '../ui/parts'
import { EmptyState } from '../../ui/EmptyState'
import { why } from '../words'

const stateName = (state: TaskState): string => {
  switch (state) {
    case 'running': return t('Running')
    case 'paused': return t('Paused')
    case 'done': return t('Done')
    case 'failed': return t('Failed')
    case 'cancelled': return t('Cancelled')
    case 'interrupted': return t('Interrupted')
    default: return state
  }
}

// The work the server is doing and has done lately, kept up to date as it changes.
export function Tasks() {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => listTasks(http))
  const jobs = useReload(() => listModuleJobs(http))
  useChanges(['tasks'], () => { reload(); jobs.reload() })
  const [busy, setBusy] = useState('')
  const tasks = value?.tasks

  const act = async (what: string, run: () => Promise<unknown>) => {
    setBusy(what)
    try { await run(); reload(); jobs.reload() } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy('') }
  }
  const running = tasks?.some((x) => x.kind === 'housekeeping' && x.state === 'running')
  return (
    <>
      <PageHead title={t('Tasks')} desc={t('The work the server is doing and has done lately, newest first.')} />
      <Section title={t('Regular jobs')}>
        <Row label={t('Housekeeping')} desc={t('Clears out what’s no longer needed. It runs by itself every day.')}>
          <Button busy={busy === 'start'} disabled={running} onClick={() => void act('start', () => startTask(http, { job: 'housekeeping' }))}>{running ? t('Running') : t('Start now')}</Button>
        </Row>
        {jobs.value?.jobs.map((job) => {
          const id = job.moduleId + '/' + job.id
          return <JobRow key={id} job={job} busy={busy === id} start={() => void act(id, () => startModuleJob(http, job.moduleId, job.id))} />
        })}
      </Section>
      {failed && !tasks ? <LoadFailed what={t('Tasks')} why={why(failed)} retry={reload} />
        : !tasks ? <Spinner />
        : tasks.length === 0 ? <EmptyState title={t('Nothing has run yet')} />
        : (
          <Section title={t('Recent tasks')}>
            {tasks.map((task) => <TaskRow key={task.id} task={task} busy={busy === task.id} cancel={() => void act(task.id, () => cancelTask(http, task.id))}
              pause={() => void act(task.id, () => (task.state === 'paused' ? resumeTask : pauseTask)(http, task.id))}
              retry={() => void act(task.id, () => retryTask(http, task.id))} />)}
          </Section>
        )}
    </>
  )
}

const at = (time: string) => date(time, { dateStyle: 'medium', timeStyle: 'short' })

// Something a module has the server do now and then.
function JobRow({ job, busy, start }: { job: ModuleJob; busy: boolean; start: () => void }) {
  const said = [job.module, job.lastAt && t('Started {time}', { time: at(job.lastAt) }), job.nextAt && !job.running && t('Next: {title}', { title: at(job.nextAt) })]
  return (
    <Row label={job.title} desc={said.filter(Boolean).join(' · ')}>
      {job.byHand
        ? <Button busy={busy} disabled={job.running} onClick={start} aria-label={`${job.running ? t('Running') : t('Start now')}: ${job.title}`}>{job.running ? t('Running') : t('Start now')}</Button>
        : job.running && <span className="set-pill live">{t('Running')}</span>}
    </Row>
  )
}

type RowProps = { task: Task; busy: boolean; cancel: () => void; pause: () => void; retry: () => void }

function TaskRow({ task, busy, cancel, pause, retry }: RowProps) {
  const paused = task.state === 'paused'
  const title = tx(task.title)
  return (
    <Row label={<>{title} <span className={'set-pill' + (task.state === 'running' ? ' live' : '')}>{stateName(task.state)}</span></>}
      desc={<>
        {task.detail && <span>{task.detail} </span>}
        <span>{t('Started {time}', { time: date(task.startedAt, { dateStyle: 'medium', timeStyle: 'short' }) })}</span>
        {task.endedAt && <span> · {t('Ended {time}', { time: date(task.endedAt, { dateStyle: 'medium', timeStyle: 'short' }) })}</span>}
      </>}>
      {(task.state === 'running' || paused) && (
        <>
          <div className="app-task-bar"><Bar value={task.percent} label={t('Progress of {task}', { task: title })} /></div>
          {task.canPause && (
            <Button size="sm" busy={busy} onClick={pause} aria-label={paused ? t('Resume {title}', { title }) : t('Pause {title}', { title })}>{paused ? t('Resume') : t('Pause')}</Button>
          )}
          <Button size="sm" busy={busy} onClick={cancel} aria-label={t('Cancel {title}', { title })}>{t('Cancel')}</Button>
        </>
      )}
      {task.canRetry && <Button size="sm" busy={busy} onClick={retry} aria-label={t('Retry {title}', { title })}>{t('Retry')}</Button>}
    </Row>
  )
}
