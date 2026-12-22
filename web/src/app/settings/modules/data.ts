// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useCallback, useMemo, useRef } from 'react'
import { t } from '../../../i18n'
import { toast } from '../../../ui/Toast'
import { getStore, listModules, listTasks, type Task } from '../../api/client.generated'
import { useChanges } from '../../events'
import { useReload } from '../../forms'
import { useSession } from '../../session'
import { why } from '../../words'
import { items } from './list'

/** Installing and updating are this kind of task, one at a time. */
const KIND = 'modules'

/**
 * Everything the module pages show, kept up to date, and the work being done. While a module is being installed nothing
 * else may be changed, so `working` turns the buttons off. A task that was started here says how it ended.
 */
export function useModules() {
  const { http } = useSession()
  const mine = useRef(new Set<string>())
  const all = useReload(async () => {
    const [installed, store] = await Promise.all([listModules(http), getStore(http)])
    return { installed: installed.modules, store }
  })
  const { reload } = all
  const work = useReload(async () => {
    const tasks = (await listTasks(http)).tasks.filter((x) => x.kind === KIND)
    let ended = false
    for (const task of tasks) {
      if (task.state === 'running' || !mine.current.delete(task.id)) continue
      ended = true
      if (task.state === 'done') toast(task.detail || task.title)
      else toast(t('{task} didn’t work. {why}', { task: task.title, why: task.detail ?? '' }), { tone: 'danger' })
    }
    if (ended) reload()
    return tasks
  })
  const again = useCallback(() => { reload(); work.reload() }, [reload, work.reload])
  useChanges(['module'], reload)
  useChanges(['tasks'], work.reload)
  const list = useMemo(() => all.value ? items(all.value.installed, all.value.store) : undefined, [all.value])
  const follow = useCallback((task: Task) => { mine.current.add(task.id); work.reload() }, [work.reload])
  return {
    list, stores: all.value?.store.stores ?? [], failed: all.failed, reload: again, follow,
    working: work.value?.find((x) => x.state === 'running'),
  }
}
export type Modules = ReturnType<typeof useModules>

/** Runs something that changes a module, and says when it couldn't. True when it worked. */
export async function attempt(run: () => Promise<unknown>, done?: string): Promise<boolean> {
  try { await run(); if (done) toast(done); return true } catch (e) { toast(why(e), { tone: 'danger' }); return false }
}
