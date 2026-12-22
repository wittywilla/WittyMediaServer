// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// For administrators: the look each kind of device starts with, which may be chosen, what is required of whom, and
// whether profiles may bring themes of their own.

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
import { cleanPolicy, wrongDefaults, type Policy, type Requirement } from './model.ts'

const DEVICES: [string, string][] = [['web', tk('Web browser')], ['desktop', tk('Computer app')], ['phone', tk('Phone')], ['tablet', tk('Tablet')], ['tv', tk('Television')], ['headset', tk('Headset')]]

export function PolicyCard({ looks, themes }: { looks: LookInfo[]; themes: ThemeSummary[] }) {
  const { http } = useSession()
  const { value, failed, reload } = useReload(async () => ({
    policy: (await (await getLookPolicy(http)).json()) as Policy,
    accounts: (await listAccounts(http)).accounts,
  }))
  useChanges(['server', 'accounts'], reload)
  const [draft, setDraft] = useState<Policy | null>(null)
  const [busy, setBusy] = useState(false)
  if (failed && !value) return <LoadFailed what={t('What may be chosen')} why={why(failed)} retry={reload} />
  if (!value) return <Spinner />
  const saved = cleanPolicy(value.policy)
  const now = draft ?? saved
  const dirty = draft !== null && JSON.stringify(cleanPolicy(draft)) !== JSON.stringify(saved)
  const change = (p: Partial<Policy>) => setDraft({ ...now, ...p })
  const wrong = wrongDefaults(now)
  const allowed = now.allowed ?? []
  const save = async () => {
    if (wrong.length) { toast(t('A starting look must be one of the offered looks.'), { tone: 'danger' }); return }
    setBusy(true)
    try { await setLookPolicy(http, cleanPolicy(now) as LookPolicy); setDraft(null); reload(); toast(t('Saved'), { tone: 'ok' }) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false) }
  }
  const lookOptions = [{ value: '', label: t('Not set') }, ...looks.map((l) => ({ value: l.id, label: l.name }))]
  const themeOptions = [{ value: '', label: t('Not set') }, { value: 'auto', label: t('Automatic') }, ...themes.filter((x) => !x.own).map((x) => ({ value: x.id, label: x.name }))]
  const required = (label: string, r: Requirement | undefined, set: (r: Requirement) => void, remove?: () => void) => (
    <Row key={label} label={label} stack>
      <div className="ap-pair">
        <Select aria-label={t('{who}: required look', { who: label })} value={r?.experience ?? ''} options={lookOptions} onChange={(e) => set({ ...r, experience: e.target.value })} />
        <Select aria-label={t('{who}: required theme', { who: label })} value={r?.theme ?? ''} options={themeOptions} onChange={(e) => set({ ...r, theme: e.target.value })} />
        {remove && <Button size="sm" variant="ghost" aria-label={t('Stop requiring anything of {who}', { who: label })} onClick={remove}>{t('Remove')}</Button>}
      </div>
    </Row>
  )
  const profiles = now.required?.profiles ?? {}
  const setRequired = (p: Partial<NonNullable<Policy['required']>>) => change({ required: { ...now.required, ...p } })
  const nameOf = (id: string) => { const a = value.accounts.find((x: Account) => x.id === id); return a?.displayName || a?.name || t('Profile {id}', { id }) }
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
      {required(t('Required of everyone'), now.required?.everyone, (r) => setRequired({ everyone: r }))}
      {required(t('Required of kids'), now.required?.kids, (r) => setRequired({ kids: r }))}
      {Object.entries(profiles).map(([id, r]) => required(nameOf(id), r, (next) => setRequired({ profiles: { ...profiles, [id]: next } }),
        () => setRequired({ profiles: Object.fromEntries(Object.entries(profiles).filter(([k]) => k !== id)) })))}
      <Row label={t('Require something of one profile')}>
        <Select value="" onChange={(e) => { if (e.target.value) setRequired({ profiles: { ...profiles, [e.target.value]: {} } }) }}
          options={[{ value: '', label: t('Choose a profile…') }, ...value.accounts.filter((a: Account) => !profiles[a.id]).map((a: Account) => ({ value: a.id, label: a.displayName || a.name }))]} />
      </Row>
      <SaveBar dirty={dirty} busy={busy} save={() => void save()} discard={() => setDraft(null)} />
    </Section>
  )
}
