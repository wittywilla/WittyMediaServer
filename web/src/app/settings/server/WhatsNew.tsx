// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { t } from '../../../i18n'
import { Switch } from '../../../ui/Field'
import { toast } from '../../../ui/Toast'
import { getMyWhatsNew, setMyWhatsNew } from '../../api/client.generated'
import { useReload } from '../../forms'
import { useSession } from '../../session'
import { LoadFailed, Row, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'

export function WhatsNew() {
  const { http } = useSession()
  const { value, failed, reload, set } = useReload(() => getMyWhatsNew(http))
  const change = async (show: boolean) => {
    try { set(await setMyWhatsNew(http, { hidden: !show })) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  return (
    <Section title={t('After updates')}>
      {!value ? (failed ? <LoadFailed what={t('After updates')} why={why(failed)} retry={reload} /> : <Spinner />) : (
        <div id="playback-whats-new" className="sf-field">
          <Row label={t('Show what’s new after updates')} desc={t('Only for you. Checking the modules after an update always happens.')}>
            <Switch label={t('Show what’s new after updates')} checked={!value.hidden} onChange={(v) => void change(v)} />
          </Row>
        </div>
      )}
    </Section>
  )
}
