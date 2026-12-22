// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What a profile with limits watched and was refused, for whoever looks after it.
import { useState } from 'react'
import { date, t, tn } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Select } from '../../ui/Field'
import { ask, Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { clearAccountHistory, clearActivity, getAccountHistory, getActivity, type Account, type RefusedRequest } from '../api/client.generated'
import { Failed } from '../api/http'
import { useReload } from '../forms'
import { useMe, useSession } from '../session'
import { WatchHistoryList } from '../settings/WatchHistory'
import { mayReadTheirs } from '../settings/historyModel.ts'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'
import '../settings/lists.css'

const minutes = (seconds: number) => t('{m} min', { m: Math.round(seconds / 60) })
// A day of the server's calendar, shown as that day wherever this device is.
const day = (d: string) => date(d + 'T12:00:00', { dateStyle: 'medium' })
const PAGE = 50

function refusal(r: RefusedRequest) {
  if (r.kind === 'title') return r.title || t('A title that is gone')
  if (r.kind === 'time') return r.reason === 'bedtime' ? t('Playing after bedtime') : r.reason === 'early' ? t('Playing too early') : t('Playing with no screen time left')
  return t('Something turned off for this profile')
}

export function ActivityDialog({ account, close }: { account: Account; close: () => void }) {
  const [days, setDays] = useState(14)
  const name = account.displayName || account.name
  return (
    <Dialog title={t('What {name} watched', { name })} size="wide" onClose={close} description={t('Kept only for profiles with limits, for 90 days.')}>
      <Field label={t('How far back')}>
        <Select value={String(days)} onChange={(e) => setDays(Number(e.target.value))} options={[7, 14, 30, 90].map((n) => ({ value: String(n), label: tn('{count} day', '{count} days', n) }))} />
      </Field>
      <Report key={days} account={account} days={days} />
      <AllHistory account={account} />
    </Dialog>
  )
}

/** Everything this profile watched, not only the days reported on. Asked for when opened. */
function AllHistory({ account }: { account: Account }) {
  const { http } = useSession()
  const me = useMe()
  const [open, setOpen] = useState(false)
  if (!mayReadTheirs(me, account)) return null
  const name = account.displayName || account.name
  return (
    <details className="lic-group" onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary>{t('All watch history')}</summary>
      {open && <WatchHistoryList key={account.id} load={(cursor) => getAccountHistory(http, account.id, { cursor })} forget={() => clearAccountHistory(http, account.id)}
        question={t('Clear {name}’s watch history?', { name })} lost={t('What this profile watched and listened to is forgotten. Its places, likes and lists stay, and so does the report of recent days. This can’t be undone.')} />}
    </details>
  )
}

function Report({ account, days }: { account: Account; days: number }) {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => getActivity(http, account.id, { days }))
  const [watched, setWatched] = useState(PAGE)
  const [refused, setRefused] = useState(PAGE)
  const name = account.displayName || account.name
  const forget = async () => {
    if (!await ask({ title: t('Forget what {name} watched?', { name }), body: t('Everything written down about what this profile watched and was refused is deleted, for all 90 days. Today’s screen time stays. This can’t be undone.'), confirm: t('Forget it'), danger: true })) return
    try { await clearActivity(http, account.id); reload(); toast(t('Forgotten')) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  // 409: a profile without limits has nothing written down.
  if (failed instanceof Failed && failed.status === 409) return <p role="status">{t('Nothing is written down for a profile without limits.')}</p>
  if (failed && !value) return <LoadFailed what={t('What was watched')} why={why(failed)} retry={reload} />
  if (!value) return <Spinner />
  return (
    <div className="ui-dialog-form">
      <h3 className="app-sub">{t('Screen time')}</h3>
      {value.days.length ? <ul>{value.days.map((d) => <li key={d.day}>{day(d.day)}: {minutes(d.usedSeconds)}{d.extraSeconds > 0 && <> ({t('{time} extra given', { time: minutes(d.extraSeconds) })})</>}</li>)}</ul> : <p className="muted">{t('Nothing played.')}</p>}
      <h3 className="app-sub">{t('Watched')}</h3>
      {value.watched.length ? <ul>{value.watched.slice(0, watched).map((w) => <li key={w.day + w.itemId}>{day(w.day)}: {w.show ? `${w.show}: ${w.title}` : w.title}, {minutes(w.seconds)}</li>)}</ul> : <p className="muted">{t('Nothing watched.')}</p>}
      {value.watched.length > watched && <div><Button size="sm" onClick={() => setWatched(watched + PAGE)}>{t('Show more')}</Button></div>}
      <h3 className="app-sub">{t('Refused')}</h3>
      {value.refused.length ? <ul>{value.refused.slice(0, refused).map((r, i) => <li key={i}>{date(r.at, { dateStyle: 'medium', timeStyle: 'short' })}: {refusal(r)} ({tn('{count} time', '{count} times', r.times)})</li>)}</ul> : <p className="muted">{t('Nothing was refused.')}</p>}
      {value.refused.length > refused && <div><Button size="sm" onClick={() => setRefused(refused + PAGE)}>{t('Show more')}</Button></div>}
      <div><Button variant="danger" onClick={() => void forget()}>{t('Forget what was watched')}</Button></div>
    </div>
  )
}
