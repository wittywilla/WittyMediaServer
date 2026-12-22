// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState, type ReactNode } from 'react'
import { t, tn } from '../../i18n'
import { Button } from '../../ui/Button'
import { toast } from '../../ui/Toast'
import { getSystem, listAccounts, listLibraries } from '../api/client.generated'
import { useReload } from '../forms'
import { roleName } from '../roles'
import { CopyByHand } from '../screens/CopyByHand'
import { copyText } from '../screens/files'
import { useMe, useSession } from '../session'
import { AddDialog } from '../settings/People'
import { Port } from '../settings/Port'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'
import '../../pages/settings/settings.css'

// The steps of setup after the libraries: the people, the home network, and what was made. Each one can be passed by, and
// all of it is in Settings afterwards.

/** The people who will use the server, and adding more. */
export function PeopleStep({ head, actions }: { head: ReactNode; actions: ReactNode }) {
  const { http } = useSession()
  const me = useMe()
  const people = useReload(() => listAccounts(http))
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
      {adding && <AddDialog close={() => setAdding(false)} done={people.reload} />}
      {actions}
    </section>
  )
}

/** The addresses other devices at home open this server by. */
function Addresses() {
  const { http } = useSession()
  const system = useReload(() => getSystem(http))
  const [byHand, setByHand] = useState('')
  const s = system.value
  if (system.failed) return <LoadFailed what={t('The server’s address')} why={why(system.failed)} retry={system.reload} />
  if (!s) return <Spinner />
  if (s.localOnly || !s.lanUrls.length) return <p className="muted su-gap">{t('Right now it answers only on this computer.')}</p>
  const copy = async (address: string) => { if (await copyText(address)) toast(t('Copied')); else setByHand(address) }
  return (
    <>
      <p className="su-gap">{t('Other devices at home open:')}</p>
      <ul className="app-setup-libs">
        {s.lanUrls.slice(0, 3).map((address) => (
          <li key={address}><div><code dir="ltr">{address}</code></div><Button size="sm" aria-label={t('Copy {name}', { name: address })} onClick={() => void copy(address)}>{t('Copy')}</Button></li>
        ))}
      </ul>
      {byHand && <CopyByHand text={byHand} onClose={() => setByHand('')} />}
    </>
  )
}

export function NetworkStep({ head, actions }: { head: ReactNode; actions: ReactNode }) {
  return <section className="su-narrow">{head}<Addresses /><Port />{actions}</section>
}

/** What the server now has, as it says itself rather than as it was pressed. */
export function ReadyStep({ head, actions }: { head: ReactNode; actions: ReactNode }) {
  const { http } = useSession()
  const made = useReload(() => Promise.all([listLibraries(http), listAccounts(http)]))
  const libraries = made.value?.[0].libraries, people = made.value?.[1].accounts
  return (
    <section className="su-narrow">
      {head}
      {libraries && people && (
        <ul className="app-setup-libs" aria-label={t('What you’ve set up')}>
          <li><div><b>{libraries.length ? tn('{count} library', '{count} libraries', libraries.length) : t('No libraries yet')}</b>{libraries.map((l) => <div key={l.id} className="muted"><bdi>{l.name}</bdi></div>)}</div></li>
          <li><div><b>{tn('{count} person', '{count} people', people.length)}</b>{people.map((p) => <div key={p.id} className="muted"><bdi>{p.displayName || p.name}</bdi></div>)}</div></li>
        </ul>
      )}
      <Addresses />
      {actions}
    </section>
  )
}
