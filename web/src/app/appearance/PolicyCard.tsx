// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// For administrators, two parts of one look policy: what is required of whom (RequiredCard), and the look each kind
// of device starts with, which may be chosen and whether profiles may bring themes of their own (PolicyCard). Each
// saves only its own part over the policy as the server has it then.

import { useState } from 'react'
import { t, tk, tx } from '../../i18n'
import { Button } from '../../ui/Button'
import { Select, Switch } from '../../ui/Field'
import { toast } from '../../ui/Toast'
import { getLookPolicy, listAccounts, setLookPolicy, type Account, type LookInfo, type LookPolicy, type ThemeSummary } from '../api/client.generated'
import { useChanges } from '../events'
import { useReload } from '../forms'
import { useSession } from '../session'
import { LoadFailed, Row, SaveBar, Section, Spinner } from '../ui/parts'
import { why } from '../words'
import { cleanPolicy, kindRule, kindsOf, wrongDefaults, type Policy, type Requirement } from './model.ts'

const DEVICES: [string, string][] = [['web', tk('Web browser')], ['desktop', tk('Computer app')], ['phone', tk('Phone')], ['tablet', tk('Tablet')], ['tv', tk('Television')], ['headset', tk('Headset')]]

const KIND_NAMES: Record<string, string> = { everyone: tk('Everyone'), adults: tk('Adults'), kids: tk('Kids'), guests: tk('Guests') }

function usePolicy(own: (keyof Policy)[]) {
  const { http } = useSession()
  const read = async () => (await (await getLookPolicy(http)).json()) as Policy
  const { value, failed, reload } = useReload(async () => ({ policy: await read(), accounts: (await listAccounts(http)).accounts }))
  useChanges(['server', 'accounts'], reload)
  const [draft, setDraft] = useState<Policy | null>(null)
  const [busy, setBusy] = useState(false)
  const saved = cleanPolicy(value?.policy ?? {})
  const now = draft ?? saved
  const dirty = draft !== null && JSON.stringify(cleanPolicy(draft)) !== JSON.stringify(saved)
  const change = (p: Partial<Policy>) => setDraft({ ...now, ...p })
  const save = async () => {
    setBusy(true)
    try {
      const mine = cleanPolicy(now)
      const next = { ...cleanPolicy(await read()), ...Object.fromEntries(own.map((k) => [k, mine[k]])) }
      await setLookPolicy(http, next as LookPolicy); setDraft(null); reload(); toast(t('Saved'), { tone: 'ok' })
    } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false) }
  }
  // Setup has no Save button to miss: what is chosen there is kept at once.
  const keep = async (p: Partial<Policy>) => {
    const next = { ...now, ...p }
    setDraft(next); setBusy(true)
    try {
      const mine = cleanPolicy(next)
      await setLookPolicy(http, { ...cleanPolicy(await read()), ...Object.fromEntries(own.map((k) => [k, mine[k]])) } as LookPolicy)
      reload()
    } catch (e) { setDraft(null); toast(why(e), { tone: 'danger' }) } finally { setBusy(false) }
  }
  return { value, failed, reload, now, change, keep, busy, bar: { dirty, busy, save: () => void save(), discard: () => setDraft(null) } }
}

/** What an administrator requires: of everyone, of a kind of person, or of one profile. */
export function RequiredCard({ looks, themes, setup }: { looks: LookInfo[]; themes: ThemeSummary[]; setup?: boolean }) {
  const { value, failed, reload, now, change, keep, busy, bar } = usePolicy(['required'])
  const title = setup ? t('Looks for grown-ups, children and guests') : t('Required looks and themes')
  if (failed && !value) return <LoadFailed what={title} why={why(failed)} retry={reload} />
  if (!value) return <Spinner />
  const lookOptions = [{ value: '', label: t('Their own choice') }, ...looks.map((l) => ({ value: l.id, label: l.name }))]
  const themeOptions = [{ value: '', label: t('Their own choice') }, { value: 'auto', label: t('Automatic') }, ...themes.filter((x) => !x.own).map((x) => ({ value: x.id, label: x.name }))]
  const required = (key: string, label: string, r: Requirement | undefined, set: (r: Requirement) => void, remove?: () => void) => (
    <Row key={key} label={label} stack>
      <div className="ap-pair">
        <label className="ap-choice"><span aria-hidden="true">{t('Look')}</span>
          <Select aria-label={t('{who}: required look', { who: label })} value={r?.experience ?? ''} options={lookOptions} disabled={setup && busy} onChange={(e) => set({ ...r, experience: e.target.value })} /></label>
        <label className="ap-choice"><span aria-hidden="true">{t('Colours')}</span>
          <Select aria-label={t('{who}: required theme', { who: label })} value={r?.theme ?? ''} options={themeOptions} disabled={setup && busy} onChange={(e) => set({ ...r, theme: e.target.value })} /></label>
        {remove && <Button size="sm" variant="ghost" aria-label={t('Stop requiring anything of {who}', { who: label })} onClick={remove}>{t('Remove')}</Button>}
      </div>
    </Row>
  )
  const profiles = now.required?.profiles ?? {}
  const setRequired = (p: NonNullable<Policy['required']>) => change({ required: { ...now.required, ...p } })
  const nameOf = (id: string) => { const a = value.accounts.find((x: Account) => x.id === id); return a?.displayName || a?.name || t('Profile {id}', { id }) }
  if (setup) {
    return (
      <Section title={title} desc={t('Leave a choice to them, or decide it for everyone of that kind. You can change this later in Settings.')}>
        {['adults', 'kids', 'guests'].map((k) => required(k, tx(KIND_NAMES[k]), kindRule(now, k), (r) => void keep({ required: { ...now.required, [k]: r } })))}
      </Section>
    )
  }
  return (
    <Section id="required" title={title} desc={t('A profile’s own rule wins over the rule for its kind, and that wins over the rule for everyone. Look and theme are decided separately.')}>
      {kindsOf(value.policy).map((k) => required(k, KIND_NAMES[k] ? tx(KIND_NAMES[k]) : k, kindRule(now, k), (r) => setRequired({ [k]: r })))}
      {Object.entries(profiles).map(([id, r]) => required(`profile:${id}`, nameOf(id), r, (next) => setRequired({ profiles: { ...profiles, [id]: next } }),
        () => setRequired({ profiles: Object.fromEntries(Object.entries(profiles).filter(([k]) => k !== id)) })))}
      <Row label={t('Require something of one profile')}>
        <Select value="" onChange={(e) => { if (e.target.value) setRequired({ profiles: { ...profiles, [e.target.value]: {} } }) }}
          options={[{ value: '', label: t('Choose a profile…') }, ...value.accounts.filter((a: Account) => !profiles[a.id]).map((a: Account) => ({ value: a.id, label: a.displayName || a.name }))]} />
      </Row>
      <SaveBar {...bar} />
    </Section>
  )
}

/** What may be chosen at all. */
export function PolicyCard({ looks }: { looks: LookInfo[] }) {
  const { value, failed, reload, now, change, bar } = usePolicy(['default', 'allowed', 'profileThemes'])
  if (failed && !value) return <LoadFailed what={t('What may be chosen')} why={why(failed)} retry={reload} />
  if (!value) return <Spinner />
  const wrong = wrongDefaults(now)
  const allowed = now.allowed ?? []
  const save = () => {
    if (wrong.length) toast(t('A starting look must be one of the offered looks.'), { tone: 'danger' })
    else bar.save()
  }
  const lookOptions = [{ value: '', label: t('Not set') }, ...looks.map((l) => ({ value: l.id, label: l.name }))]
  return (
    <Section title={t('What people may choose')} desc={t('Applies to everyone on this server.')}>
      <Row label={t('Profiles may bring themes of their own')} desc={t('Up to five each, seen only by that profile.')}>
        <Switch label={t('Profiles may bring themes of their own')} checked={now.profileThemes === true} onChange={(profileThemes) => change({ profileThemes })} />
      </Row>
      <Row label={t('Offered looks')} desc={t('With none ticked, every look is offered.')} stack>
        <div className="ap-ticks">
          {looks.map((l) => (
            <label key={l.id}><input type="checkbox" checked={allowed.includes(l.id)} onChange={(e) => change({ allowed: e.target.checked ? [...allowed, l.id] : allowed.filter((x) => x !== l.id) })} /> {l.name}</label>
          ))}
        </div>
      </Row>
      {DEVICES.map(([id, name]) => (
        <Row key={id} label={t('Starting look: {device}', { device: tx(name) })} desc={wrong.includes(id) ? <span className="error" role="alert">{t('This look isn’t offered.')}</span> : undefined}>
          <Select value={now.default?.[id] ?? ''} options={lookOptions} onChange={(e) => change({ default: { ...now.default, [id]: e.target.value } })} />
        </Row>
      ))}
      <SaveBar {...bar} save={save} />
    </Section>
  )
}
