// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useState } from 'react'
import { t } from '../../i18n'
import { getServer } from '../api/client.generated'
import { useSession } from '../session'
import { PageHead, Section } from '../ui/parts'

/** How long a restart may take before the page says it hasn't come back. */
const PATIENCE_MS = 120_000

/** Shown while the server restarts. It waits for the server to go away and come back, then starts the app again. */
export function Restarting({ title, words, late, patience = PATIENCE_MS }: { title: string; words: string; late: string; patience?: number }) {
  const { http } = useSession()
  const [gaveUp, setGaveUp] = useState(false)
  useEffect(() => {
    let live = true
    let timer = 0
    let wentAway = false
    const started = Date.now()
    const look = async () => {
      const up = await getServer(http).then(() => true, () => false)
      if (!live) return
      if (!up) wentAway = true
      // It may be away for less than the time between two looks.
      else if (wentAway || Date.now() - started > 8000) { location.assign('/'); return }
      if (Date.now() - started > patience) { setGaveUp(true); return }
      timer = window.setTimeout(() => void look(), 1000)
    }
    timer = window.setTimeout(() => void look(), 1000)
    return () => { live = false; window.clearTimeout(timer) }
  }, [http, patience])
  return (
    <>
      <PageHead title={title} />
      <Section title={t('Please wait')}>
        <div role="status" className="set-prose"><p>{gaveUp ? late : words}</p>{!gaveUp && <p>{t('This page moves on by itself when it’s done.')}</p>}</div>
      </Section>
    </>
  )
}
