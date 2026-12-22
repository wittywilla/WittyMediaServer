// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Playing on other devices, and watch parties: the owner's switches, and which accounts may steer other people's
// devices. The remote itself is at /remote.
import { Link } from 'react-router-dom'
import { t } from '../../../i18n'
import { btnClass } from '../../../ui/Button'
import { Select, Switch } from '../../../ui/Field'
import { toast } from '../../../ui/Toast'
import { changeSettings, getSettings, listRemoteControlAccounts, setRemoteControlAccount, type RemoteAccount, type SettingsChange } from '../../api/client.generated'
import { useChanges } from '../../events'
import { useReload } from '../../forms'
import { roleName } from '../../roles'
import { useSession } from '../../session'
import { LoadFailed, PageHead, Row, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'

export function RemoteControlSettings() {
  const { http } = useSession()
  const { value: s, failed, reload, set } = useReload(() => getSettings(http))
  useChanges(['server'], reload)
  const head = <PageHead title={t('Remote control and watch parties')} desc={t('Playing on another device, and watching together.')} />
  if (failed && !s) return <>{head}<LoadFailed what={t('Settings')} why={why(failed)} retry={reload} /></>
  if (!s) return <>{head}<Spinner /></>
  const change = async (to: SettingsChange) => {
    try { set(await changeSettings(http, to)); toast(t('Saved')) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  // The server says whether it has the switch: without it, watch parties are simply on.
  const parties = s.values?.syncplay
  const off = parties === false
  return (
    <>
      {head}
      <Section title={t('Play on other devices')} desc={t('Any signed-in device can be played on and steered from another. Everyone controls devices signed in as their own account. Nobody can play something on a device that its account, or their own, isn’t allowed to see.')}>
        <Row label={t('Allow playing on other devices')}>
          <Switch label={t('Allow playing on other devices')} checked={s.remoteControl} onChange={(remoteControl) => void change({ remoteControl })} />
        </Row>
        <Row label={t('The remote')}><Link className={btnClass(undefined, 'sm')} to="/remote">{t('Open the remote')}</Link></Row>
        <Accounts off={!s.remoteControl} />
      </Section>
      <Section title={t('Watch parties')} desc={t('People watch the same thing at the same moment, each on their own screen, with a code to join. Each person’s own limits still decide what they can see.')}>
        {typeof parties === 'boolean' && (
          <Row label={t('Allow watch parties')}>
            <Switch label={t('Allow watch parties')} checked={parties} onChange={(v) => void change({ values: { syncplay: v } })} />
          </Row>
        )}
        <Row label={t('Who can start one')} desc={t('Anyone signed in can join one they have the code for.')}>
          <Select value={s.syncplayCreate} disabled={off} onChange={(e) => void change({ syncplayCreate: e.target.value })}
            options={[{ value: 'everyone', label: t('Everyone') }, { value: 'adults', label: t('Adults') }, { value: 'admins', label: t('Only administrators') }]} />
        </Row>
      </Section>
    </>
  )
}

function Accounts({ off }: { off: boolean }) {
  const { http } = useSession()
  const { value, failed, reload, set } = useReload(() => listRemoteControlAccounts(http))
  useChanges(['accounts'], reload)
  if (failed && !value) return <LoadFailed what={t('Accounts')} why={why(failed)} retry={reload} />
  if (!value) return <Spinner />
  const change = async (a: RemoteAccount, controlOthers: boolean) => {
    try {
      const now = await setRemoteControlAccount(http, a.id, { controlOthers })
      set({ ...value, accounts: value.accounts.map((x) => (x.id === a.id ? now : x)) })
    } catch (e) { toast(why(e), { tone: 'danger' }); reload() }
  }
  return (
    <>
      {value.accounts.map((a) => (
        <Row key={a.id} label={a.displayName || a.name} desc={`${roleName(a.role)} · ${a.controlOthers ? t('Can control devices signed in as anyone') : t('Controls only their own devices')}`}>
          <Switch label={t('{name} can control other people’s devices', { name: a.displayName || a.name })} checked={a.controlOthers} disabled={off} onChange={(v) => void change(a, v)} />
        </Row>
      ))}
    </>
  )
}
