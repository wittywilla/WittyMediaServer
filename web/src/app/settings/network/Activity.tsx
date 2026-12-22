// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the activity button records and who sees it, and whether you see it. The list itself is drawn by the server.
import { useState } from 'react'
import { t } from '../../../i18n'
import { Button } from '../../../ui/Button'
import { Input, Select, Switch } from '../../../ui/Field'
import { ask } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import { useUserPref } from '../../../ui/userPrefs'
import { changeSettings, clearTaskHistory, getSettings, type Settings } from '../../api/client.generated'
import { useChanges } from '../../events'
import { useReload } from '../../forms'
import { useMe, useSession } from '../../session'
import { LoadFailed, PageHead, Row, SaveBar, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import { countIn } from './model'

export function ActivitySettings() {
  const me = useMe()
  return (
    <>
      <PageHead title={t('Activity')} desc={t('The button that shows library scans and other background work.')} />
      <Yours />
      {me.role === 'admin' && <Server />}
    </>
  )
}

function Yours() {
  const [hidden, setHidden] = useUserPref<boolean>('activityHidden', false)
  return (
    <Section title={t('On this account')}>
      <Row label={t('Show the activity button')} desc={t('Only changes what you see, and only where the owner lets your account see it.')}>
        <Switch label={t('Show the activity button')} checked={!hidden} onChange={(v) => void setHidden(!v).catch((e) => toast(why(e), { tone: 'danger' }))} />
      </Row>
    </Section>
  )
}

function Server() {
  const { http } = useSession()
  const { value, failed, reload, set } = useReload(() => getSettings(http))
  useChanges(['server'], reload)
  if (failed && !value) return <LoadFailed what={t('Settings')} why={why(failed)} retry={reload} />
  if (!value) return <Spinner />
  return <><Choices saved={value} set={set} /><History /></>
}

const viewers = () => [
  { value: 'admins', label: t('Only administrators') },
  { value: 'adults', label: t('Adult profiles too') },
  { value: 'everyone', label: t('Everyone, including kids and guests') },
]

// Each setting is shown only when the server has it.
function Choices({ saved, set }: { saved: Settings; set: (s: Settings) => void }) {
  const { http } = useSession()
  const [draft, setDraft] = useState<Record<string, unknown>>({})
  const [problems, setProblems] = useState<{ count?: string; days?: string }>({})
  const [busy, setBusy] = useState(false)
  const has = (k: string) => saved.values?.[k] !== undefined
  const at = (k: string) => draft[k] ?? saved.values?.[k]
  const put = (k: string, v: unknown) => setDraft((d) => ({ ...d, [k]: v }))
  const dirty = Object.entries(draft).some(([k, v]) => String(v) !== String(saved.values?.[k]))
  const save = async () => {
    const values: Record<string, unknown> = { ...draft }
    const found: { count?: string; days?: string } = {}
    if ('activityKeepCount' in draft) {
      const n = countIn(String(draft.activityKeepCount), 10, 5000)
      if (n === undefined) found.count = t('A number from 10 to 5000.'); else values.activityKeepCount = n
    }
    if ('activityKeepDays' in draft) {
      const n = countIn(String(draft.activityKeepDays), 1, 365)
      if (n === undefined) found.days = t('A number from 1 to 365.'); else values.activityKeepDays = n
    }
    setProblems(found)
    if (found.count || found.days) return
    setBusy(true)
    try { set(await changeSettings(http, { values })); setDraft({}); toast(t('Settings saved')) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false) }
  }
  const off = has('activityEnabled') && at('activityEnabled') === false
  if (!['activityEnabled', 'activityViewers', 'statsViewers', 'activityKeepCount', 'activityKeepDays'].some(has)) return null
  return (
    <form noValidate onSubmit={(e) => { e.preventDefault(); if (dirty && !busy) void save() }}>
      <Section title={t('On this server')} desc={t('For everyone on this server.')}>
        {has('activityEnabled') && (
          <Row label={t('Activity button')} desc={t('Off hides it from everyone, administrators too. Background work carries on, and is still in the log.')}>
            <Switch label={t('Activity button')} checked={at('activityEnabled') === true} onChange={(v) => put('activityEnabled', v)} />
          </Row>
        )}
        {has('activityViewers') && (
          <Row label={t('Who else can see it')} desc={t('Administrators always can. Anyone else gets a read-only view of the libraries they can see, with no file names, no one else’s details and no controls.')}>
            <Select value={String(at('activityViewers'))} disabled={off} onChange={(e) => put('activityViewers', e.target.value)} options={viewers()} />
          </Row>
        )}
        {has('statsViewers') && (
          <Row label={t('Who else can see statistics')} desc={t('For the statistics module and the apps. Anyone but an administrator sees only the server’s name and uptime, their own streams and the libraries they can see.')}>
            <Select value={String(at('statsViewers'))} onChange={(e) => put('statsViewers', e.target.value)} options={viewers()} />
          </Row>
        )}
        {has('activityKeepCount') && (
          <Row label={t('Keep at most')} desc={problems.count ? <span className="error" role="alert">{problems.count}</span> : t('Between 10 and 5000 finished tasks. The oldest go first when either limit is reached.')}>
            <Input type="number" min={10} max={5000} value={String(at('activityKeepCount'))} aria-invalid={!!problems.count} onChange={(e) => put('activityKeepCount', e.target.value)} />
          </Row>
        )}
        {has('activityKeepDays') && (
          <Row label={t('For no longer than')} desc={problems.days ? <span className="error" role="alert">{problems.days}</span> : t('Between 1 and 365 days.')}>
            <Input type="number" min={1} max={365} value={String(at('activityKeepDays'))} aria-invalid={!!problems.days} onChange={(e) => put('activityKeepDays', e.target.value)} />
          </Row>
        )}
      </Section>
      <SaveBar dirty={dirty} busy={busy} save={() => void save()} discard={() => { setDraft({}); setProblems({}) }} />
    </form>
  )
}

function History() {
  const { http } = useSession()
  const clear = async () => {
    if (!await ask({ title: t('Clear the activity history?'), body: t('Finished work stops being listed. The server’s log keeps its own record, and anything going on now carries on.'), confirm: t('Clear history'), danger: true })) return
    try { await clearTaskHistory(http); toast(t('History cleared')) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  return (
    <Section title={t('History')}>
      <Row label={t('Clear the history')} desc={t('Removes every finished task.')}>
        <Button variant="danger" size="sm" onClick={() => void clear()}>{t('Clear history')}</Button>
      </Row>
    </Section>
  )
}
