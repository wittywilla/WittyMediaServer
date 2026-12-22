// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The music player's way into a listening party: on the song that is playing. Not for a station, which has no place in
// time a room could agree on. Shown only where this profile may use parties; not known is no.
import { t } from '../../i18n'
import { IconUsers } from '../../icons'
import { IconButton } from '../../ui/Button'
import { getSyncplay } from '../api/client.generated'
import { useReload } from '../forms'
import { openWatchParty } from '../remote/RemoteProvider'
import { useSession } from '../session'
import { allowed } from './party'

export function PartyButton({ item, at }: { item: string; at?: () => number }) {
  const { http } = useSession()
  const { value } = useReload(() => getSyncplay(http))
  const can = allowed(value)
  if (!can.start && !can.join) return null
  return <IconButton label={t('Listening party')} hideTip onClick={() => openWatchParty(item, at?.())}><IconUsers /></IconButton>
}
