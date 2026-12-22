// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useState } from 'react'
import { Link } from 'react-router-dom'
import { t } from '../../../i18n'
import { IconClose, IconRight } from '../../../icons'
import { IconButton } from '../../../ui/Button'
import { toast } from '../../../ui/Toast'
import { listCrashes, markCrashSeen } from '../../api/client.generated'
import { useSession } from '../../session'
import { why } from '../../words'

// A crash an administrator hasn't looked at yet is pointed out on every settings page but the logs, which show it
// themselves. Asked again on leaving the logs, where it may just have been dealt with.
export function CrashNotice({ onLogs }: { onLogs: boolean }) {
  const { http } = useSession()
  const [unseen, setUnseen] = useState<string[]>([])
  useEffect(() => {
    if (onLogs) return
    let gone = false
    listCrashes(http).then((r) => { if (!gone) setUnseen(r.crashes.filter((c) => !c.seen && c.kind !== 'saved').map((c) => c.id)) }, () => {})
    return () => { gone = true }
  }, [http, onLogs])
  if (onLogs || !unseen.length) return null
  const dismiss = () => {
    Promise.all(unseen.map((id) => markCrashSeen(http, id))).catch((e) => toast(why(e), { tone: 'danger' }))
    setUnseen([])
  }
  return (
    <div className="set-notice-row">
      <Link className="set-notice" to="/settings/logs?tab=crashes"><span>{t('The server stopped unexpectedly. See what happened')}</span><IconRight /></Link>
      <IconButton label={t('Dismiss this notice')} onClick={dismiss}><IconClose /></IconButton>
    </div>
  )
}
