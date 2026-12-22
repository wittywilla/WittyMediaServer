// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The port this server answers on, the addresses at home, and whether apps at home can find it.
import { t } from '../../../i18n'
import { Switch } from '../../../ui/Field'
import { toast } from '../../../ui/Toast'
import { changeSettings, getSettings } from '../../api/client.generated'
import { useChanges } from '../../events'
import { useReload } from '../../forms'
import { useSession } from '../../session'
import { LoadFailed, PageHead, Row, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import { Addresses } from '../Addresses'
import { Port } from '../Port'
import { readSettingsFile } from './settingsFile'

export function NetworkSettings() {
  return (
    <>
      <PageHead title={t('Network')} desc={t('The port this server answers on, the addresses devices at home use, and how apps find it.')} />
      <Port />
      {readSettingsFile && <SettingsFileNote read={readSettingsFile} />}
      <Section title={t('Addresses at home')}><div className="app-pad"><Addresses /></div></Section>
      <Discovery />
    </>
  )
}

function SettingsFileNote({ read }: { read: NonNullable<typeof readSettingsFile> }) {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => read(http))
  if (!value) return failed ? <LoadFailed what={t('The settings file')} why={why(failed)} retry={reload} /> : null
  return (
    <Section title={t('The settings file')}>
      <Row label={t('Where it is')} desc={<bdi>{value.path}</bdi>} />
      {value.skipped.length > 0 && <div className="app-pad" role="status">
        <p>{t('Some lines of the settings file were skipped')}</p>
        <ul>{value.skipped.map((line, i) => <li key={i}><bdi>{line}</bdi></li>)}</ul>
      </div>}
    </Section>
  )
}

function Discovery() {
  const { http } = useSession()
  const { value, failed, reload, set } = useReload(() => getSettings(http))
  useChanges(['server'], reload)
  const change = async (lanDiscovery: boolean) => {
    try { set(await changeSettings(http, { lanDiscovery })); toast(t('Saved')) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  return (
    <Section title={t('Home network discovery')}>
      {failed && !value ? <LoadFailed what={t('Settings')} why={why(failed)} retry={reload} />
        : !value ? <Spinner />
        : (
          <Row label={t('Let apps at home find this server')} desc={t('While this is on, its name, version and a random id can be seen by anything on your home network.')}>
            <Switch label={t('Let apps at home find this server')} checked={value.lanDiscovery} onChange={(v) => void change(v)} />
          </Row>
        )}
    </Section>
  )
}
