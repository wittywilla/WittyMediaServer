// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Fix matches: the titles whose match with a metadata source needs a person's eye, what was taken out of libraries,
// what was changed lately, and a library's naming rules. Which list, library, search and page is kept in the address,
// so a list can be reloaded, bookmarked and gone back to.

import { useEffect, useState } from 'react'
import { useSearchParams } from 'react-router-dom'
import { num, t, tn } from '../../i18n'
import { Tabs } from '../../ui/Choice'
import { Field, Input, Select } from '../../ui/Field'
import { getMatchQueue, listLibraries } from '../api/client.generated'
import { useReload } from '../forms'
import { useMe, useSession } from '../session'
import { LoadFailed, PageHead, Section, Spinner } from '../ui/parts'
import { why } from '../words'
import { History, Removed } from './matches/Past'
import { Review } from './matches/Review'
import { Rules } from './matches/Rules'
import { isQueue, PAGE, pageOf, tabOf, TABS, type Tab } from './matches/logic'
import './matches/matches.css'

export const tabName = (tab: Tab): string => {
  switch (tab) {
    case 'review': return t('Needs a look')
    case 'unmatched': return t('No match')
    case 'low': return t('Not sure')
    case 'ok': return t('Looks right')
    case 'manual': return t('You chose')
    case 'none': return t('Left alone')
    case 'all': return t('Everything')
    case 'removed': return t('Removed')
    case 'history': return t('History')
    case 'rules': return t('Naming rules')
  }
}

export function Matches() {
  // The menu keeps others out; the page holds on its own too, and asks the server nothing for them.
  if (useMe().role !== 'admin') return <><PageHead title={t('Fix matches')} /><Section><p className="set-prose">{t('This page is for administrators.')}</p></Section></>
  return <AdminMatches />
}

function AdminMatches() {
  const { http } = useSession()
  const [params, setParams] = useSearchParams()
  const tab = tabOf(params.get('tab'))
  const library = params.get('library') || ''
  const search = params.get('search') || ''
  const put = (changes: Record<string, string>) => setParams((was) => {
    const next = new URLSearchParams(was)
    for (const [k, v] of Object.entries(changes)) { if (v) next.set(k, v); else next.delete(k) }
    return next
  }, { replace: true })

  const libraries = useReload(() => listLibraries(http))
  // The list is asked for on its own tabs; beside them only its counts are, for the numbers on the tabs.
  const state = isQueue(tab) ? tab : 'review'
  const page = pageOf(params.get('page'))
  const asking = JSON.stringify([library, state, isQueue(tab) ? search : '', isQueue(tab) ? page : 0])
  const queue = useReload(() => getMatchQueue(http, { ...(library ? { library } : {}), state, ...(isQueue(tab) && search ? { search } : {}), limit: isQueue(tab) ? PAGE : 1, offset: isQueue(tab) ? (page - 1) * PAGE : 0 }).then((list) => ({ list, asking })))
  const { reload } = queue
  // What is shown is the answer to what the address asks now; an older answer only lends its counts meanwhile.
  const [asked, setAsked] = useState(asking)
  useEffect(() => { if (asked !== asking) { setAsked(asking); reload() } }, [asked, asking, reload])
  const list = queue.value?.asking === asking ? queue.value.list : undefined

  // Typed text reaches the address once the typing pauses.
  const [typed, setTyped] = useState(search)
  useEffect(() => { setTyped(search) }, [search])
  useEffect(() => {
    if (typed === search) return
    const timer = window.setTimeout(() => put({ search: typed, page: '' }), 300)
    return () => window.clearTimeout(timer)
  }, [typed]) // eslint-disable-line react-hooks/exhaustive-deps

  const counts = new Map((queue.value?.list.counts || []).map((c) => [c.state, c.count]))
  const names = libraries.value?.libraries || []
  return (
    <>
      <PageHead title={t('Fix matches')} desc={t('Titles the server wasn’t sure about when it looked them up. Choose the right one, or leave a title as it is.')} />
      <Tabs value={tab} label={t('Fix matches')} panelId="mx-panel" onChange={(v) => put({ tab: v === 'review' ? '' : v, page: '' })}
        items={TABS.map((v) => ({ value: v, label: <span>{tabName(v)}</span>, badge: counts.has(v) ? <span className="mx-count" aria-label={tn('{count} title', '{count} titles', counts.get(v)!)}>{num(counts.get(v)!)}</span> : undefined }))} />
      <div className="mx-filters">
        <Field label={t('Library')}>
          <Select value={library} onChange={(e) => put({ library: e.target.value, page: '' })}
            options={[{ value: '', label: t('Every library') }, ...names.map((l) => ({ value: l.id, label: l.name }))]} />
        </Field>
        {isQueue(tab) && (
          <Field label={t('Find a title')} className="mx-find">
            <Input type="search" value={typed} onChange={(e) => setTyped(e.target.value)} maxLength={200} />
          </Field>
        )}
      </div>
      <div id="mx-panel" role="tabpanel" aria-label={tabName(tab)}>
        {tab === 'removed' ? <Removed library={library} libraries={names} />
          : tab === 'history' ? <History changed={reload} />
          : tab === 'rules' ? <Rules library={library} />
          : queue.failed && !list ? <LoadFailed what={t('The titles')} why={why(queue.failed)} retry={reload} />
          : !list ? <Spinner />
          : <Review key={asking} queue={list} tab={tab} library={library} search={search} page={pageOf(params.get('page'), list.total)} toPage={(n) => put({ page: n > 1 ? String(n) : '' })} reload={reload} />}
      </div>
    </>
  )
}
