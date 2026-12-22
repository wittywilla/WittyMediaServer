// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState, type ReactNode } from 'react'
import { t, tn } from '../../i18n'
import { Button } from '../../ui/Button'
import { listAccounts, listLibraries } from '../api/client.generated'
import { useReload } from '../forms'
import { roleName } from '../roles'
import { useMe, useSession } from '../session'
import { Addresses } from '../settings/Addresses'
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
