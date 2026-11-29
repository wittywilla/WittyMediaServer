// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useState } from 'react'
import { Switch } from '../../ui'
import { toast } from '../../ui'
import { loadWhatsNewHidden, saveWhatsNewHidden } from '../setup/postUpdateApi'
import { Row, Section } from './ui'
import { t, tk } from '../../i18n'

// After an update across a minor version, post-update setup shows what's new once its Modules step is done. Each
// administrator can turn that step off for themself; the Modules step always runs.
export function WhatsNewPref() {
  const [hidden, setHidden] = useState<boolean | null>(null)
  useEffect(() => { loadWhatsNewHidden().then(setHidden).catch(() => setHidden(false)) }, [])
  if (hidden === null) return null
  const change = (show: boolean) => {
    setHidden(!show)
    saveWhatsNewHidden(!show).catch((e) => { setHidden(show); toast(e instanceof Error ? e.message : String(e), { tone: 'danger' }) })
  }
  return (
    <Section title={tk('After updates')}>
      <Row label={t("Show what's new after updates")} desc={t('Only for you. Checking the modules after an update always happens.')}>
        <Switch checked={!hidden} onChange={change} label={t("Show what's new after updates")} />
      </Row>
    </Section>
  )
}
