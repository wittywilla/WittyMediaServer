// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Your year: what this profile watched and listened to, from its own play log.

import { useEffect, useState } from 'react'
import { Link, useSearchParams } from 'react-router-dom'
import { num, t, tn } from '../../i18n'
import { Button } from '../../ui/Button'
import { EmptyState } from '../../ui/EmptyState'
import { Select } from '../../ui/Field'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { clearWatchHistory, getYearInReview, type ReviewEntry, type YearReview } from '../api/client.generated'
import { useSession } from '../session'
import { LoadFailed, PageHead, Section, Spinner } from '../ui/parts'
import { why } from '../words'
import { creatorPath } from './model'
import './browse.css'

const spent = (seconds: number): string => {
  const m = Math.round(seconds / 60)
  return m < 60 ? tn('{count} minute', '{count} minutes', m) : tn('{count} hour', '{count} hours', Math.round(m / 60))
}
const month = (i: number) => new Intl.DateTimeFormat(document.documentElement.lang || undefined, { month: 'short' }).format(new Date(2001, i, 1))
// The busiest day comes as YYYYMMDD.
const day = (n: number) => new Intl.DateTimeFormat(document.documentElement.lang || undefined, { dateStyle: 'long' }).format(new Date(Math.floor(n / 10000), Math.floor(n / 100) % 100 - 1, n % 100))

function Top({ title, list, to }: { title: string; list: ReviewEntry[]; to?: (id: string) => string }) {
  if (!list.length) return null
  return (
    <Section title={title}>
      <ol className="br-top">
        {list.map((e, i) => (
          <li key={i}>
            <span>{to && e.id ? <Link to={to(e.id)}>{e.name}</Link> : e.name}{e.sub && <span className="muted"> · {e.sub}</span>}</span>
            <span className="muted">{spent(e.seconds)}</span>
          </li>
        ))}
      </ol>
    </Section>
  )
}

export function Review() {
  const { http } = useSession()
  const [params, setParams] = useSearchParams()
  const year = Number(params.get('year')) || undefined
  const [data, setData] = useState<YearReview | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const [n, setN] = useState(0)
  useEffect(() => {
    let on = true
    setData(null); setFailed(null)
    getYearInReview(http, year ? { year } : {}).then((r) => { if (on) setData(r) }, (e) => { if (on) setFailed(e) })
    return () => { on = false }
  }, [http, year, n])

  const clear = async () => {
    if (!await ask({ title: t('Clear your history?'), body: t('Everything you have watched and listened to is forgotten, for good. Your places in videos and books stay.'), confirm: t('Clear my history'), danger: true })) return
    try { await clearWatchHistory(http); toast(t('Your history is cleared.'), { tone: 'ok' }); setN((x) => x + 1) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }

  if (failed) return <LoadFailed what={t('Your year')} why={why(failed)} retry={() => setN((x) => x + 1)} />
  if (!data) return <Spinner />
  const top = Math.max(1, ...data.byMonth)
  return (
    <div className="br-page">
      <PageHead title={t('Your year')} actions={data.years.length > 1 && (
        <Select aria-label={t('Year')} value={String(data.year)} onChange={(e) => setParams({ year: e.target.value })}
          options={(data.years.includes(data.year) ? data.years : [data.year, ...data.years]).map((y) => ({ value: String(y), label: String(y) }))} />
      )} />
      {data.items === 0
        ? <EmptyState title={t('Nothing yet for {year}', { year: data.year })} text={t('What you watch and listen to shows up here.')} />
        : <>
          <dl className="br-totals">
            <div><dt>{t('Time spent')}</dt><dd>{spent(data.seconds)}</dd></div>
            <div><dt>{t('Titles')}</dt><dd>{num(data.items)}</dd></div>
            <div><dt>{t('Days you came by')}</dt><dd>{num(data.days)}</dd></div>
            <div><dt>{t('Longest run')}</dt><dd>{tn('{count} day', '{count} days', data.longestRun)}</dd></div>
            {!!data.busiestDay && <div><dt>{t('Biggest day')}</dt><dd>{spent(data.busiestSeconds ?? 0)}<span className="muted">{day(data.busiestDay)}</span></dd></div>}
          </dl>
          <Section title={t('Month by month')}>
            <ol className="br-months">
              {data.byMonth.map((s, i) => <li key={i}><span className="br-bar" aria-hidden="true"><i style={{ blockSize: (s / top) * 100 + '%' }} /></span><span>{month(i)}</span><span className="sr-only">{spent(s)}</span></li>)}
            </ol>
          </Section>
          <Top title={t('What it was spent on')} list={data.byType} />
          <Top title={t('Top shows')} list={data.topShows} to={(id) => '/show/' + encodeURIComponent(id)} />
          <Top title={t('Top movies and videos')} list={data.topTitles} to={(id) => '/item/' + encodeURIComponent(id)} />
          <Top title={t('Top artists')} list={data.topArtists} />
          <Top title={t('Top creators')} list={data.topCreators} to={creatorPath} />
          <Top title={t('Top genres')} list={data.topGenres} />
        </>}
      <div className="br-tools"><Button variant="ghost" size="sm" onClick={() => void clear()}>{t('Clear my history')}</Button></div>
    </div>
  )
}
