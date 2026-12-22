// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Sign-in and security. Your own password, two-step sign-in and devices are on Your account; here is what an
// administrator decides for the whole server, and everyone's signed-in devices.
import { useState } from 'react'
import { Link } from 'react-router-dom'
import { date, t, tn } from '../../../i18n'
import { Button, btnClass } from '../../../ui/Button'
import { Select, Switch } from '../../../ui/Field'
import { ask } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import {
  changeSettings, clearRemoteLockouts, deleteOtherSessions, deleteSession, getSettings, listAccounts, listSessions, resetTwoFactor,
  type Account, type Session, type SettingsChange,
} from '../../api/client.generated'
import { useChanges } from '../../events'
import { useReload } from '../../forms'
import { roleName } from '../../roles'
import { useMe, useSession } from '../../session'
import { LoadFailed, PageHead, Row, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import { loosens } from './model'
import './network.css'

export function SecuritySettings() {
  const me = useMe()
  const admin = me.role === 'admin'
  return (
    <>
      <PageHead title={t('Sign-in and security')} desc={t('Where you are signed in, and how accounts on this server are protected.')} />
      <Own />
      {admin && <><SigningIn /><OtherDevices /><TwoStepOthers /><Waiting /></>}
    </>
  )
}

function Own() {
  const { http } = useSession()
  const me = useMe()
  const [busy, setBusy] = useState(false)
  const adult = me.role === 'admin' || me.role === 'adult'
  const others = async () => {
    if (!await ask({ title: t('Sign out everywhere except on this device?'), body: t('Your other devices have to sign in again.'), confirm: t('Sign out the others'), danger: true })) return
    setBusy(true)
    try {
      const { ended } = await deleteOtherSessions(http)
      toast(tn('One device signed out', '{count} devices signed out', ended))
    } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false) }
  }
  return (
    <Section title={t('Your own sign-in')}>
      <Row label={adult ? t('Password, two-step sign-in and your devices') : t('Your devices')} desc={t('Sign out one device there, or change how you sign in.')}>
        <Link className={btnClass(undefined, 'sm')} to="/settings/account">{t('Open Your account')}</Link>
      </Row>
      <Row label={t('Sign out everywhere else')} desc={t('Every device signed in to your account, except this one.')}>
        <Button size="sm" busy={busy} onClick={() => void others()}>{t('Sign out the others')}</Button>
      </Row>
    </Section>
  )
}

function SigningIn() {
  const { http } = useSession()
  const { value: s, failed, reload, set } = useReload(() => getSettings(http))
  useChanges(['server'], reload)
  if (failed && !s) return <LoadFailed what={t('Settings')} why={why(failed)} retry={reload} />
  if (!s) return <Spinner />
  const change = async (to: SettingsChange) => {
    try { set(await changeSettings(http, to)); toast(t('Saved')) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  const screen = async (signInScreen: string) => {
    if (loosens('signInScreen', signInScreen) && !await ask({ title: t('Show pictures on the sign-in screen?'), body: t('Anyone who reaches the sign-in screen at home sees who has an account here.'), confirm: t('Show them') })) return
    await change({ signInScreen })
  }
  const away = async (profilesAway: boolean) => {
    if (loosens('profilesAway', profilesAway) && !await ask({ title: t('Show the pictures away from home?'), body: t('Anyone who reaches the sign-in page from outside sees who has an account here. Passwords are still needed.'), confirm: t('Show them') })) return
    await change({ profilesAway })
  }
  const pin = async (pairingPin: boolean) => {
    if (loosens('pairingPin', pairingPin) && !await ask({ title: t('Approve devices without a PIN?'), body: t('Someone could then trick a person into approving a device they can’t see, by sending them its code.'), confirm: t('Turn the PIN off'), danger: true })) return
    await change({ pairingPin })
  }
  return (
    <Section title={t('Signing in')} desc={t('For everyone on this server.')}>
      <Row label={t('Sign-in screen')} desc={t('Pictures to pick from, or a form for a name and password.')}>
        <Select value={s.signInScreen} onChange={(e) => void screen(e.target.value)}
          options={[{ value: 'profiles', label: t('Pictures to pick from') }, { value: 'names', label: t('Name and password') }]} />
      </Row>
      <Row label={t('Show the pictures away from home')} desc={t('Away from home everyone still needs their password, and kids’ accounts without one can’t sign in.')}>
        <Switch label={t('Show the pictures away from home')} checked={s.profilesAway} disabled={s.signInScreen !== 'profiles'} onChange={(v) => void away(v)} />
      </Row>
      <Row label={t('Devices show a PIN')} desc={t('A device that asks to be approved shows a PIN that changes every 30 seconds, and approving it takes the PIN.')}>
        <Switch label={t('Devices show a PIN')} checked={s.pairingPin} onChange={(v) => void pin(v)} />
      </Row>
    </Section>
  )
}

const places = (s: Session) => s.place === 'internet' ? t('from the internet') : s.place === 'vpn' ? t('through a VPN') : s.place === 'home' ? t('on your home network') : s.place === 'machine' ? t('on the server’s computer') : ''

const PAGE = 20

function OtherDevices() {
  const { http } = useSession()
  const me = useMe()
  const { value, failed, reload } = useReload(() => listSessions(http))
  useChanges(['accounts'], reload)
  const [shown, setShown] = useState(PAGE)
  const [busy, setBusy] = useState('')
  if (failed && !value) return <LoadFailed what={t('Signed-in devices')} why={why(failed)} retry={reload} />
  if (!value) return <Spinner />
  const list = value.sessions.filter((s) => s.accountId !== me.id)
  const out = async (s: Session) => {
    if (!await ask({ title: t('Sign out {device}?', { device: s.device }), body: t('{name} has to sign in on it again.', { name: s.accountName }), confirm: t('Sign out'), danger: true })) return
    setBusy(s.id)
    try { await deleteSession(http, s.id); toast(t('{device} is signed out', { device: s.device })); reload() } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy('') }
  }
  return (
    <Section title={t('Other people’s devices')} desc={t('Where other accounts are signed in.')}>
      {!list.length && <p className="set-prose">{t('Nobody else is signed in.')}</p>}
      {list.slice(0, shown).map((s) => (
        <Row key={s.id} label={<>{s.accountName}: {s.device}{s.streaming && <span className="net-pill">{t('Playing now')}</span>}{s.plainAway && <span className="net-pill">{t('Unencrypted')}</span>}</>}
          desc={[t('Last used {time}', { time: date(s.lastSeenAt, { dateStyle: 'medium', timeStyle: 'short' }) }), places(s), s.address].filter(Boolean).join(' · ')}>
          <Button size="sm" busy={busy === s.id} onClick={() => void out(s)} aria-label={t('Sign out {device}', { device: `${s.accountName}: ${s.device}` })}>{t('Sign out')}</Button>
        </Row>
      ))}
      {list.length > shown && <div className="app-pad"><Button size="sm" onClick={() => setShown(shown + PAGE)}>{t('Show more')}</Button></div>}
    </Section>
  )
}

function TwoStepOthers() {
  const { http } = useSession()
  const me = useMe()
  const { value, failed, reload } = useReload(() => listAccounts(http))
  useChanges(['accounts'], reload)
  if (failed && !value) return <LoadFailed what={t('People')} why={why(failed)} retry={reload} />
  if (!value) return <Spinner />
  const list = value.accounts.filter((a) => a.twoFactor && a.id !== me.id)
  const reset = async (a: Account) => {
    const name = a.displayName || a.name
    if (!await ask({ title: t('Turn off two-factor sign-in for {name}?', { name }), body: t('Do this only if you know it’s really them who lost their phone. They are signed out everywhere.'), confirm: t('Turn it off'), danger: true })) return
    try { await resetTwoFactor(http, a.id); toast(t('Turned off for {name}', { name })); reload() } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  return (
    <Section title={t('Other people’s two-factor sign-in')} desc={t('Who else signs in with a code from their phone. Turn it off for someone who lost their phone and recovery codes. Another administrator’s can only be reset on the server’s own computer.')}>
      {!list.length && <p className="set-prose">{t('Nobody else uses it.')}</p>}
      {list.map((a) => (
        <Row key={a.id} label={a.displayName || a.name} desc={roleName(a.role)}>
          {a.role !== 'admin' && <Button size="sm" onClick={() => void reset(a)} aria-label={t('Turn off two-factor sign-in for {name}?', { name: a.displayName || a.name })}>{t('Turn off')}</Button>}
        </Row>
      ))}
    </Section>
  )
}

function Waiting() {
  const { http } = useSession()
  const clear = async () => {
    if (!await ask({ title: t('Let everyone try signing in again?'), body: t('Whoever is waiting after wrong passwords can try again at once, including someone guessing.'), confirm: t('Let them try') })) return
    try { await clearRemoteLockouts(http); toast(t('Everyone can try again')) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  return (
    <Section title={t('Wrong passwords')}>
      <Row label={t('Waiting after wrong passwords')} desc={t('After several wrong passwords, the next try has to wait.')}>
        <Button size="sm" onClick={() => void clear()}>{t('Let everyone try again')}</Button>
      </Row>
    </Section>
  )
}
