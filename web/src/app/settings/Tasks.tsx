// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState } from 'react'
import { date, t, tx } from '../../i18n'
import { Button } from '../../ui/Button'
import { toast } from '../../ui/Toast'
import { cancelTask, clearTaskHistory, forgetTask, listTasks, pauseTask, resumeTask, retryTask, startTask, type Task, type TaskAction, type TaskState } from '../api/client.generated'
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

const actionName = (action: TaskAction): string => {
  switch (action) {
    case 'cancel': return t('Cancel')
    case 'pause': return t('Pause')
    case 'resume': return t('Resume')
    case 'retry': return t('Try again')
    default: return action
  }
}

// The work the server is doing and has done lately, kept up to date as it changes.
export function Tasks() {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => listTasks(http, {}))
  useChanges(['tasks'], reload)
  const [busy, setBusy] = useState('')
  const tasks = value?.tasks

  const act = async (what: string, run: () => Promise<unknown>) => {
    setBusy(what)
    try { await run(); reload() } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy('') }
  }
  const run = (task: Task, action: TaskAction | 'forget') => void act(task.id, () => {
    switch (action) {
      case 'pause': return pauseTask(http, task.id)
      case 'resume': return resumeTask(http, task.id)
      case 'retry': return retryTask(http, task.id)
      case 'forget': return forgetTask(http, task.id)
      default: return cancelTask(http, task.id)
    }
  })
  const running = tasks?.some((x) => x.kind === 'housekeeping' && x.state === 'running')
  return (
    <>
      <PageHead title={t('Tasks')} desc={t('The work the server is doing and has done lately, newest first.')} />
      <Section title={t('Regular jobs')}>
        <Row label={t('Housekeeping')} desc={t('Clears out what’s no longer needed. It runs by itself every day.')}>
          <Button busy={busy === 'start'} disabled={running} onClick={() => void act('start', () => startTask(http, { job: 'housekeeping' }))}>{running ? t('Running') : t('Start now')}</Button>
        </Row>
      </Section>
      {failed && !tasks ? <LoadFailed what={t('Tasks')} why={why(failed)} retry={reload} />
        : !tasks ? <Spinner />
        : tasks.length === 0 ? <EmptyState title={t('Nothing has run yet')} />
        : (
          <Section title={t('Recent tasks')}>
            {tasks.map((task) => <TaskRow key={task.id} task={task} busy={busy === task.id} run={(action) => run(task, action)} />)}
            <Row label={t('Clear the history')} desc={t('Forgets every finished task. What is still running stays.')}>
              <Button busy={busy === 'clear'} onClick={() => void act('clear', () => clearTaskHistory(http))}>{t('Clear')}</Button>
            </Row>
          </Section>
        )}
    </>
  )
}

function TaskRow({ task, busy, run }: { task: Task; busy: boolean; run: (action: TaskAction | 'forget') => void }) {
  const title = tx(task.title)
  const going = task.state === 'running' || task.state === 'paused'
  return (
    <Row label={<>{title} <span className={'set-pill' + (task.state === 'running' ? ' live' : '')}>{stateName(task.state)}</span></>}
      desc={<>
        {task.detail && <span>{task.detail} </span>}
        <span>{t('Started {time}', { time: date(task.startedAt, { dateStyle: 'medium', timeStyle: 'short' }) })}</span>
        {task.endedAt && <span> · {t('Ended {time}', { time: date(task.endedAt, { dateStyle: 'medium', timeStyle: 'short' }) })}</span>}
      </>}>
      {going && <div className="app-task-bar"><Bar value={task.percent} label={t('Progress of {task}', { task: title })} /></div>}
      {task.actions?.map((action) => (
        <Button key={action} size="sm" busy={busy} onClick={() => run(action)} aria-label={`${actionName(action)}: ${title}`}>{actionName(action)}</Button>
      ))}
      {!going && <Button size="sm" busy={busy} onClick={() => run('forget')} aria-label={t('Forget {title}', { title })}>{t('Forget')}</Button>}
    </Row>
  )
}
