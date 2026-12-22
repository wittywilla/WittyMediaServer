// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState } from 'react'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { toast } from '../../ui/Toast'
import { getSystem } from '../api/client.generated'
import { useReload } from '../forms'
import { CopyByHand } from '../screens/CopyByHand'
import { copyText } from '../screens/files'
import { useSession } from '../session'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'

/** The addresses other devices at home open this server by. */
export function Addresses() {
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
