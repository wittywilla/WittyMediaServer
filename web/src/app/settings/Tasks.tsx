// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useCallback, useEffect, useRef, useState } from 'react'
import { date, t, tx } from '../../i18n'
import { Button } from '../../ui/Button'
import { Select } from '../../ui/Field'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { cancelTask, clearTaskHistory, forgetTask, listModuleJobs, listTaskHistory, listTasks, pauseTask, resumeTask, retryTask, startModuleJob, startTask, type ModuleJob, type Task, type TaskState } from '../api/client.generated'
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
      <History />
    </>
  )
}

const ENDED: TaskState[] = ['done', 'failed', 'cancelled', 'interrupted']
const PAGE = 50

// What has finished, kept across restarts: newest first, a page at a time.
function History() {
  const { http } = useSession()
  const [state, setState] = useState('')
  const [tasks, setTasks] = useState<Task[] | null>(null)
  const [more, setMore] = useState(false)
  const [busy, setBusy] = useState(false)
  const [failed, setFailed] = useState<unknown>(null)
  // Answers to an older question are thrown away.
  const asked = useRef(0)
  const pages = useRef(1)

  const load = useCallback(async () => {
    const mine = ++asked.current
    pages.current = 1
    try {
      const page = await listTaskHistory(http, { limit: PAGE, ...(state ? { state: state as TaskState } : {}) })
      if (mine !== asked.current) return
      setTasks(page.tasks); setMore(page.more); setFailed(null)
    } catch (e) { if (mine === asked.current) setFailed(e) }
  }, [http, state])
  useEffect(() => { setTasks(null); setFailed(null); void load() }, [load])
  // Someone reading older pages isn't thrown back to the top.
  useChanges(['tasks'], () => { if (pages.current === 1) void load() })

  const older = async () => {
    const before = tasks?.at(-1)?.id
    if (!before) return
    const mine = asked.current
    setBusy(true)
    try {
      const page = await listTaskHistory(http, { limit: PAGE, before, ...(state ? { state: state as TaskState } : {}) })
      if (mine !== asked.current) return
      pages.current++
      setTasks((was) => [...(was ?? []), ...page.tasks]); setMore(page.more)
    } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false) }
  }
  const forget = async (task: Task) => {
    try { await forgetTask(http, task.id); setTasks((was) => was?.filter((x) => x.id !== task.id) ?? null) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  const clear = async () => {
    if (!await ask({ title: t('Clear the history?'), body: t('Every finished task is forgotten, for everyone. What is still going on stays. This can’t be undone.'), confirm: t('Clear it'), danger: true })) return
    try { await clearTaskHistory(http); await load() } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  return (
    <Section title={t('History')} desc={t('Finished tasks, newest first.')} actions={<>
      <Select aria-label={t('Which tasks to show')} value={state} onChange={(e) => setState(e.target.value)}
        options={[{ value: '', label: t('All') }, ...ENDED.map((s) => ({ value: s, label: stateName(s) }))]} />
      <Button size="sm" variant="ghost" disabled={!tasks?.length} onClick={() => void clear()}>{t('Clear history')}</Button>
    </>}>
      {failed ? <LoadFailed what={t('History')} why={why(failed)} retry={() => void load()} />
        : !tasks ? <Spinner />
        : tasks.length === 0 ? <p className="muted app-pad" role="status">{t('Nothing here yet.')}</p>
        : <>
          {tasks.map((task) => (
            <Row key={task.id} label={<>{tx(task.title)} <span className="set-pill">{stateName(task.state)}</span></>}
              desc={[task.detail, task.library?.name, t('Started {time}', { time: at(task.startedAt) }), task.endedAt && t('Ended {time}', { time: at(task.endedAt) })].filter(Boolean).join(' · ')}>
              <Button size="sm" variant="ghost" onClick={() => void forget(task)} aria-label={t('Forget {title}, started {time}', { title: tx(task.title), time: at(task.startedAt) })}>{t('Forget')}</Button>
            </Row>
          ))}
          {more && <div className="app-actions app-pad"><Button busy={busy} onClick={() => void older()}>{t('Older')}</Button></div>}
        </>}
    </Section>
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
          {(paused ? task.canResume : task.canPause) && (
            <Button size="sm" busy={busy} onClick={pause} aria-label={paused ? t('Resume {title}', { title }) : t('Pause {title}', { title })}>{paused ? t('Resume') : t('Pause')}</Button>
          )}
          {task.canCancel && <Button size="sm" busy={busy} onClick={cancel} aria-label={t('Cancel {title}', { title })}>{t('Cancel')}</Button>}
        </>
      )}
      {task.canRetry && <Button size="sm" busy={busy} onClick={retry} aria-label={t('Retry {title}', { title })}>{t('Retry')}</Button>}
    </Row>
  )
}
