// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The port this server answers on, the addresses at home, and whether apps at home can find it.
import { Button } from '../../../ui/Button'
import { t } from '../../../i18n'
import { Switch } from '../../../ui/Field'
import { toast } from '../../../ui/Toast'
import { changeSettings, getSettings, getSettingsFile } from '../../api/client.generated'
import { useChanges } from '../../events'
import { useReload } from '../../forms'
import { useSession } from '../../session'
import { LoadFailed, PageHead, Row, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import { Addresses } from '../Addresses'
import { Port } from '../Port'

export function NetworkSettings() {
  return (
    <>
      <PageHead title={t('Network')} desc={t('The port this server answers on, the addresses devices at home use, and how apps find it.')} />
      <Port />
      <SettingsFileNote />
      <Section title={t('Addresses at home')}><div className="app-pad"><Addresses /></div></Section>
      <Discovery />
    </>
  )
}

// The plain-text settings file, and what the next start would stop at.
function SettingsFileNote() {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => getSettingsFile(http))
  if (!value) return failed ? <LoadFailed what={t('The settings file')} why={why(failed)} retry={reload} /> : null
  return (
    <Section title={t('The settings file')} actions={<Button size="sm" variant="ghost" onClick={reload}>{t('Check again')}</Button>}>
      <Row label={value.exists ? t('Where it is') : t('There is none. One would be read from here.')} desc={<bdi>{value.path}</bdi>} />
      <div className="app-pad" role="status">
        {value.unreadable ? <p className="error">{t('It can’t be read: {why}', { why: value.unreadable })}</p>
          : value.mistakes.length > 0 ? <>
            <p className="error">{t('The server won’t start again until these are put right:')}</p>
            <ul>{value.mistakes.map((m, i) => <li key={i}>{m.line !== undefined && <>{t('Line {n}', { n: m.line })}: </>}{m.key && <><bdi><code>{m.key}</code></bdi> </>}<bdi>{m.message}</bdi></li>)}</ul>
          </> : value.exists && <p>{t('Nothing in it is wrong.')}</p>}
      </div>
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
