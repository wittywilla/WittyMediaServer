// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What this account watched in a year, added up by the server from its own record. Nothing leaves the server.
import { useState } from 'react'
import { Link } from 'react-router-dom'
import { date, num, t, tn } from '../../i18n'
import { LinkButton } from '../../ui/Button'
import { EmptyState } from '../../ui/EmptyState'
import { Select } from '../../ui/Field'
import { getYearInReview, type ReviewEntry, type YearReview } from '../api/client.generated'
import { useReload } from '../forms'
import { useSession } from '../session'
import { Bar, LoadFailed, PageHead, Row, Section, Spinner } from '../ui/parts'
import { why } from '../words'
import './lists.css'

const spent = (seconds: number) => {
  const minutes = Math.round(seconds / 60)
  return minutes < 60 ? tn('{count} minute', '{count} minutes', minutes) : tn('{count} hour', '{count} hours', Math.round(seconds / 360) / 10)
}
const monthName = (m: number) => new Intl.DateTimeFormat(document.documentElement.lang || 'en', { month: 'long' }).format(new Date(2000, m, 1))
// YYYYMMDD, as the server counts days.
const dayOf = (n: number) => new Date(Math.floor(n / 10000), Math.floor(n / 100) % 100 - 1, n % 100)

export function YourYear() {
  const { http } = useSession()
  const [year, setYear] = useState<number>()
  return (
    <>
      <PageHead title={t('Your year')} desc={t('What this account watched and listened to, added up from its own record on this server.')} />
      <Review key={year ?? 'now'} year={year} choose={setYear} http={http} />
    </>
  )
}

function Review({ year, choose, http }: { year?: number; choose: (y: number) => void; http: ReturnType<typeof useSession>['http'] }) {
  const { value: r, failed, reload } = useReload(() => getYearInReview(http, year === undefined ? undefined : { year }))
  if (!r) return failed ? <LoadFailed what={t('Your year')} why={why(failed)} retry={reload} /> : <Spinner />
  const years = r.years.includes(r.year) ? r.years : [r.year, ...r.years]
  return (
    <>
      {years.length > 1 && <p><Select aria-label={t('Year')} value={String(r.year)} onChange={(e) => choose(Number(e.target.value))} options={years.map((y) => ({ value: String(y), label: String(y) }))} /></p>}
      <p><LinkButton to={'/page/' + encodeURIComponent('timeline/' + r.year)}>{t('Month by month with pictures')}</LinkButton></p>
      {r.items === 0 ? <EmptyState title={t('Nothing watched in {year}', { year: String(r.year) })} text={t('What you watch and listen to adds up here.')} /> : <Full r={r} />}
    </>
  )
}

function Full({ r }: { r: YearReview }) {
  const most = Math.max(...r.byMonth, 1)
  return (
    <>
      <Section title={t('In {year}', { year: String(r.year) })}>
        <Row label={t('Time spent')} desc={tn('{count} title', '{count} titles', r.items)}>{spent(r.seconds)}</Row>
        <Row label={t('Days you came by')}>{num(r.days)}</Row>
        <Row label={t('Longest run of days')}>{tn('{count} day', '{count} days', r.longestRun)}</Row>
        {!!r.busiestDay && !!r.busiestSeconds && <Row label={t('Biggest day')} desc={date(dayOf(r.busiestDay), { dateStyle: 'long' })}>{spent(r.busiestSeconds)}</Row>}
      </Section>
      <Section title={t('Month by month')}>
        {r.byMonth.map((s, m) => s > 0 && (
          <Row key={m} label={monthName(m)} desc={spent(s)}><Bar label={monthName(m)} value={Math.round((s / most) * 100)} /></Row>
        ))}
      </Section>
      <Top title={t('Most watched')} list={r.topTitles} at="item" />
      <Top title={t('Shows')} list={r.topShows} at="show" />
      <Top title={t('Artists')} list={r.topArtists} />
      <Top title={t('Creators')} list={r.topCreators} />
      <Top title={t('Genres')} list={r.topGenres} />
      <Top title={t('By kind of library')} list={r.byType} />
    </>
  )
}

function Top({ title, list, at }: { title: string; list: ReviewEntry[]; at?: 'item' | 'show' }) {
  if (!list.length) return null
  return (
    <Section title={title}>
      <ol className="app-paths">
        {list.map((e, i) => (
          <li key={e.id ?? e.name + i}>
            <Row label={at && e.id ? <Link to={`/${at}/${encodeURIComponent(e.id)}`}><bdi>{e.name}</bdi></Link> : <bdi>{e.name}</bdi>} desc={e.sub}>{spent(e.seconds)}</Row>
          </li>
        ))}
      </ol>
    </Section>
  )
}
