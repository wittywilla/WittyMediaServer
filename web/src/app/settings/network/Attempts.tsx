// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Devices that tried to connect from away, and where each failed.
import { useState } from 'react'
import { date, t, tn } from '../../../i18n'
import { Button } from '../../../ui/Button'
import { listP2pAttempts } from '../../api/client.generated'
import { useReload } from '../../forms'
import { useSession } from '../../session'
import { LoadFailed, Spinner } from '../../ui/parts'
import { why } from '../../words'

const PAGE = 20

export function Attempts() {
  const [open, setOpen] = useState(false)
  return (
    <div className="away-tries">
      <h3>{t('Recent tries')}</h3>
      <p className="muted">{t('Devices that tried to connect from away, and where each failed.')}</p>
      {open ? <AttemptList /> : <div className="app-pad"><Button size="sm" onClick={() => setOpen(true)}>{t('Show recent tries')}</Button></div>}
    </div>
  )
}

function AttemptList() {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => listP2pAttempts(http))
  const [shown, setShown] = useState(PAGE)
  if (failed && !value) return <LoadFailed what={t('Recent tries')} why={why(failed)} retry={reload} />
  if (!value) return <Spinner />
  return (
    <>
      {!value.attempts.length && <p className="set-prose">{t('No device has tried yet.')}</p>}
      <ul className="app-pad net-list">
        {value.attempts.slice(0, shown).map((a) => (
          <li key={a.at + a.device + a.kind}>
            <b>{a.name || a.short}</b><span className="net-pill">{a.ok ? t('Connected') : t('Failed')}</span>
            <small>{[date(a.at, { dateStyle: 'medium', timeStyle: 'short' }), a.listed ? '' : t('Not on the list'), a.title, a.reason, a.count > 1 ? tn('One try', '{count} tries', a.count) : ''].filter(Boolean).join(' · ')}</small>
          </li>
        ))}
      </ul>
      {value.attempts.length > shown && <div className="app-pad"><Button size="sm" onClick={() => setShown(shown + PAGE)}>{t('Show more')}</Button></div>}
    </>
  )
}
