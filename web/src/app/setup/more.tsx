// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState, type ReactNode } from 'react'
import { t, tn } from '../../i18n'
import { useDevice } from '../../sdui/useDevice'
import { Button } from '../../ui/Button'
import { Select, Switch } from '../../ui/Field'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { changeRemote, changeSettings, getRemote, getSettings, listAccounts, listLibraries, listModules } from '../api/client.generated'
import { useLooks } from '../appearance/data'
import { NameSection } from '../appearance/NameSection'
import { PolicyCard, RequiredCard } from '../appearance/PolicyCard'
import { Bring } from '../bring/Bring'
import { useReload } from '../forms'
import { roleName } from '../roles'
import { useMe, useSession } from '../session'
import { Addresses } from '../settings/Addresses'
import { AddDialog } from '../settings/People'
import { Port } from '../settings/Port'
import { TwoStep } from '../settings/YourAccount'
import { Brand, LoadFailed, Row, Section, Spinner } from '../ui/parts'
import { why } from '../words'
import '../appearance/appearance.css'
import '../shared/settings/settings.css'

// The smaller steps of setup. Each one can be passed by, and all of it is in Settings afterwards.

export type StepProps = { head: ReactNode; actions: ReactNode }

/** The server's name and its colours. */
export function NameStep({ head, actions }: StepProps) {
  const { server } = useSession()
  const device = useDevice()
  const looks = useLooks(device.formFactor)
  return (
    <section className="su-narrow">
      {head}
      <p className="su-name-now"><Brand server={server} /></p>
      {looks.value ? (
        <details className="su-more">
          <summary>{t('Change the name, colors and logo')}</summary>
          <NameSection themes={looks.value.themes} />
        </details>
      ) : looks.failed ? <LoadFailed what={t('The name')} why={why(looks.failed)} retry={looks.reload} /> : <Spinner />}
      {actions}
    </section>
  )
}

/** The people who will use the server, adding more, and what look each kind of them gets; in advanced setup, what may be chosen. */
export function PeopleStep({ head, actions, advanced }: StepProps & { advanced: boolean }) {
  const { http } = useSession()
  const me = useMe()
  const device = useDevice()
  const people = useReload(() => listAccounts(http))
  const looks = useLooks(device.formFactor)
  const [adding, setAdding] = useState(false)
  return (
    <section className="su-narrow">
      {head}
      {people.failed ? <LoadFailed what={t('People')} why={why(people.failed)} retry={people.reload} /> : !people.value ? <Spinner /> : (
        <>
          <ul className="app-setup-libs" aria-label={t('People')}>
            {people.value.accounts.map((p) => <li key={p.id}><div><b><bdi>{p.displayName || p.name}</bdi></b> <span className="muted">{roleName(p.role)}{p.id === me.id ? ' · ' + t('You') : ''}</span></div></li>)}
          </ul>
          <Button onClick={() => setAdding(true)}>{t('Add a person')}</Button>
        </>
      )}
      {looks.value && (
        <details className="su-more">
          <summary>{t('Set looks by age')}</summary>
          <RequiredCard setup looks={looks.value.looks.looks} themes={looks.value.themes} />
          {advanced && <PolicyCard looks={looks.value.looks.looks} />}
        </details>
      )}
      {adding && <AddDialog close={() => setAdding(false)} done={people.reload} />}
      {actions}
    </section>
  )
}

/** Bringing things over from another server: the same as in Settings. */
export function BringStep({ head, actions }: StepProps) {
  return <section className="su-narrow">{head}<Bring />{actions}</section>
}

export function NetworkStep({ head, actions }: StepProps) {
  const { http } = useSession()
  const settings = useReload(() => getSettings(http))
  const find = async (lanDiscovery: boolean) => {
    try { settings.set(await changeSettings(http, { lanDiscovery })) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  return (
    <section className="su-narrow">
      {head}
      <Addresses />
      <Port />
      {settings.value && (
        <Section>
          <Row label={t('Find this server automatically')} desc={t('Apps on your home network can find it. Its name and version are visible to them.')}>
            <Switch label={t('Find this server automatically')} checked={settings.value.lanDiscovery} onChange={(v) => void find(v)} />
          </Row>
        </Section>
      )}
      {actions}
    </section>
  )
}

const METHODS = ['', 'tailscale', 'netbird', 'router', 'proxy', 'vps']
const methodName = (m: string) => {
  switch (m) {
    case 'tailscale': case 'netbird': return t('A private network (VPN): {name}', { name: m === 'netbird' ? 'NetBird' : 'Tailscale' })
    case 'router': return t('A port forwarded by your router')
    case 'proxy': return t('A reverse proxy')
    case 'vps': return t('A rented server in front')
    default: return t('Not chosen')
  }
}

export function RemoteStep({ head, actions }: StepProps) {
  return <section className="su-narrow">{head}<Away />{actions}</section>
}

/** Whether devices away from home can connect, and how. Turning it on asks first: it lets the server be reached. */
function Away({ short }: { short?: boolean }) {
  const { http } = useSession()
  const remote = useReload(() => getRemote(http))
  const change = async (to: { enabled?: boolean; method?: string }) => {
    if (to.enabled && !await ask({ title: t('Let this server be reached from away?'), body: t('Devices outside your home network can then reach the sign-in page. Every account that may be used away needs its password.'), confirm: t('Turn it on') })) return
    try { remote.set(await changeRemote(http, to)) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  const s = remote.value?.settings
  if (!remote.value || !s) return remote.failed ? <LoadFailed what={t('Away from home')} why={why(remote.failed)} retry={remote.reload} /> : <Spinner />
  return (
    <Section>
      <Row label={t('Let devices away from home connect')} desc={t('Off, only your home network reaches this server.')}>
        <Switch label={t('Let devices away from home connect')} checked={s.enabled} disabled={remote.value.forced} onChange={(enabled) => void change({ enabled })} />
      </Row>
      {s.enabled && !short && (
        <Row label={t('How they get in')} desc={t('The details, such as the address and encryption, are in Settings.')}>
          <Select aria-label={t('How they get in')} value={s.method} disabled={remote.value.forced} onChange={(e) => void change({ method: e.target.value })}
            options={METHODS.map((m) => ({ value: m, label: methodName(m) }))} />
        </Row>
      )}
      {remote.value.publicUrl && <Row label={t('Address from outside')} desc={<bdi>{remote.value.publicUrl}</bdi>} />}
    </Section>
  )
}

export function TwoStepStep({ head, actions }: StepProps) {
  return <section className="su-narrow">{head}<TwoStep />{actions}</section>
}

/** What the server now has, as it says itself rather than as it was pressed. */
export function ReadyStep({ head, actions }: StepProps) {
  const { http } = useSession()
  const made = useReload(() => Promise.all([listLibraries(http), listAccounts(http), listModules(http)]))
  const libraries = made.value?.[0].libraries, people = made.value?.[1].accounts, modules = made.value?.[2].modules
  return (
    <section className="su-narrow">
      {head}
      {libraries && people && modules && (
        <ul className="app-setup-libs" aria-label={t('What you’ve set up')}>
          <li><div><b>{libraries.length ? tn('{count} library', '{count} libraries', libraries.length) : t('No libraries yet')}</b><div className="muted su-names">{libraries.map((l) => <span key={l.id}><bdi>{l.name}</bdi></span>)}</div></div></li>
          <li><div><b>{tn('{count} person', '{count} people', people.length)}</b><div className="muted su-names">{people.map((p) => <span key={p.id}><bdi>{p.displayName || p.name}</bdi></span>)}</div></div></li>
          {modules.length > 0 && <li><div><b>{tn('{count} module', '{count} modules', modules.length)}</b><div className="muted su-names">{modules.map((m) => <span key={m.id}><bdi>{m.name}</bdi></span>)}</div></div></li>}
        </ul>
      )}
      <Addresses />
      <Away short />
      {actions}
    </section>
  )
}
