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
  changeSettings, changeTwoFactorRules, clearLockout, clearRemoteLockouts, deleteOtherSessions, deleteSession, getMySecurity, getSecurity, getSettings,
  getTwoFactorRules, listAccounts, listSecurityFindings, listSessions, resetTwoFactor,
  type Account, type Lockout, type SecurityFinding, type Session, type SettingsChange, type TwoFactorRulesChange,
} from '../../api/client.generated'
import { Failed } from '../../api/http'
import { useChanges } from '../../events'
import { useReload } from '../../forms'
import { roleName } from '../../roles'
import { useMe, useSession } from '../../session'
import { LoadFailed, PageHead, Row, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import { loosens, lockoutChoice } from './model'
import './network.css'

export function SecuritySettings() {
  const me = useMe()
  const admin = me.role === 'admin'
  return (
    <>
      <PageHead title={t('Sign-in and security')} desc={me.role === 'admin' || me.role === 'adult' ? t('Where you are signed in, and how accounts on this server are protected.') : t('Where you are signed in.')} />
      <Own />
      {admin && <><Findings /><SigningIn /><TwoStepRules /><OtherDevices /><TwoStepOthers /><Waiting /></>}
    </>
  )
}

function Own() {
  const { http } = useSession()
  const me = useMe()
  const [busy, setBusy] = useState(false)
  const mine = useReload(() => getMySecurity(http))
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
      {mine.value?.twoFactorAsked && <p className="set-prose">{t('This server asks your account for two-step sign-in where you are now.')}</p>}
      <Row label={adult ? t('Password, two-step sign-in and your devices') : t('Your devices')} desc={adult ? t('Sign out one device there, or change how you sign in.') : t('Sign out one device there.')}>
        <Link className={btnClass(undefined, 'sm')} to="/settings/account">{t('Open your account')}</Link>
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
    if (!await ask({ title: t('Turn off two-step sign-in for {name}?', { name }), body: t('Do this only if you know it’s really them who lost their phone. They are signed out everywhere.'), confirm: t('Turn it off'), danger: true })) return
    try { await resetTwoFactor(http, a.id); toast(t('Turned off for {name}', { name })); reload() } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  return (
    <Section title={t('Other people’s two-step sign-in')} desc={t('Who else signs in with a code from their phone. Turn it off for someone who lost their phone and recovery codes. Another administrator’s can only be reset on the server’s own computer.')}>
      {!list.length && <p className="set-prose">{t('Nobody else uses it.')}</p>}
      {list.map((a) => (
        <Row key={a.id} label={a.displayName || a.name} desc={roleName(a.role)}>
          {a.role !== 'admin' && <Button size="sm" onClick={() => void reset(a)} aria-label={t('Turn off two-step sign-in for {name}?', { name: a.displayName || a.name })}>{t('Turn off')}</Button>}
        </Row>
      ))}
    </Section>
  )
}

// What an administrator should do something about.
function Findings() {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => Promise.all([listSecurityFindings(http), getSecurity(http)]))
  useChanges(['accounts', 'server'], reload)
  if (failed && !value) return <LoadFailed what={t('Warnings')} why={why(failed)} retry={reload} />
  if (!value) return <Spinner />
  const [{ findings }, { weakAccounts }] = value
  const weak = weakAccounts.filter((a) => !a.unknown)
  const found = findings.map((f, i) => ({ key: `${f.kind}-${f.accountId ?? i}`, ...finding(f) })).filter((f) => f.words)
  return (
    <Section title={t('Warnings')}>
      {!found.length && !weak.length && <p className="set-prose">{t('Nothing to see to.')}</p>}
      {found.map((f) => (
        <Row key={f.key} label={f.words}>
          <Link className={btnClass(undefined, 'sm')} to={f.to} aria-label={t('See to it: {what}', { what: f.words })}>{t('See to it')}</Link>
        </Row>
      ))}
      {weak.map((a) => {
        const words = t('{name} has a weak password.', { name: a.name })
        return (
          <Row key={'weak-' + a.id} label={words}>
            <Link className={btnClass(undefined, 'sm')} to="/settings/people" aria-label={t('See to it: {what}', { what: words })}>{t('See to it')}</Link>
          </Row>
        )
      })}
    </Section>
  )
}

function finding(f: SecurityFinding): { words: string; to: string } {
  const name = f.accountName ?? ''
  switch (f.kind) {
    case 'noPassword': return { words: t('{name} has no password, so anyone at home can sign in to that account.', { name }), to: '/settings/people' }
    case 'adminWithoutTwoFactor': return { words: t('{name} is an administrator and signs in with a password only.', { name }), to: '/settings/people' }
    case 'openAway': return { words: t('The server can be reached from away from home while accounts are this open.'), to: '/settings/remote' }
    case 'noParentsPin': return { words: t('There are kids’ accounts and no parents’ PIN.'), to: '/settings/people' }
    default: return { words: '', to: '' }
  }
}

function TwoStepRules() {
  const { http } = useSession()
  const { value, failed, reload, set } = useReload(() => getTwoFactorRules(http))
  useChanges(['server'], reload)
  const [problem, setProblem] = useState('')
  if (failed && !value) return <LoadFailed what={t('Who needs two-step sign-in')} why={why(failed)} retry={reload} />
  if (!value) return <Spinner />
  // Asks for the password again first, by itself.
  const change = async (to: TwoFactorRulesChange) => {
    setProblem('')
    try { set(await changeTwoFactorRules(http, to)); toast(t('Saved')) } catch (e) {
      setProblem(e instanceof Failed && e.status === 409 ? t('Set up two-step sign-in on your own account first, under Your account.') : why(e))
    }
  }
  const admins = async (on: boolean) => {
    if (await ask(on
      ? { title: t('Ask every administrator for two-step sign-in?'), body: t('An administrator without it can do nothing until it is set up, one who is signed in now too.'), confirm: t('Ask for it') }
      : { title: t('Stop asking administrators for two-step sign-in?'), body: t('Their password alone would sign them in.'), confirm: t('Stop asking'), danger: true })) await change({ admins: on })
  }
  const away = async (on: boolean) => {
    if (await ask(on
      ? { title: t('Ask for two-step sign-in away from home?'), body: t('Whoever is away without it has to set it up. Kids and guests can’t have it, so they can only use the server at home.'), confirm: t('Ask for it') }
      : { title: t('Stop asking for two-step sign-in away from home?'), body: t('A password alone would sign in from anywhere.'), confirm: t('Stop asking'), danger: true })) await change({ away: on })
  }
  return (
    <Section title={t('Who needs two-step sign-in')} desc={t('If a rule ever keeps every administrator out, run “wittymediaserver reset-2fa-rule” on the server’s own computer.')}>
      <Row label={t('Every administrator')} desc={t('Administrators have to use two-step sign-in.')}>
        <Switch label={t('Every administrator')} checked={value.admins} onChange={(v) => void admins(v)} />
      </Row>
      <Row label={t('Everyone away from home')} desc={t('Kids and guests can’t use it, so they can only use the server at home.')}>
        <Switch label={t('Everyone away from home')} checked={value.away} onChange={(v) => void away(v)} />
      </Row>
      {problem && <p className="error app-pad" role="alert">{problem}</p>}
    </Section>
  )
}

function Waiting() {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => getSecurity(http))
  const clear = async () => {
    if (!await ask({ title: t('Let everyone try signing in again?'), body: t('Whoever is waiting after wrong passwords can try again at once, including someone guessing.'), confirm: t('Let them try') })) return
    try { await clearRemoteLockouts(http); toast(t('Everyone can try again')); reload() } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  const one = async (l: Lockout, who: string) => {
    const choice = lockoutChoice(l)
    if (!choice || !await ask({ title: t('Let {who} try signing in again?', { who }), body: t('The next try doesn’t have to wait, including for someone guessing.'), confirm: t('Let them try') })) return
    try { await clearLockout(http, choice); toast(t('{who} can try again', { who })) } catch (e) {
      // It isn't waiting any longer, which is what was wanted.
      if (!(e instanceof Failed && e.status === 404)) toast(why(e), { tone: 'danger' })
    } finally { reload() }
  }
  const at = (iso: string) => date(iso, { dateStyle: 'medium', timeStyle: 'short' })
  return (
    <Section title={t('Wrong passwords')} desc={t('After several wrong passwords, the next try has to wait.')}>
      {failed && !value ? <LoadFailed what={t('Who is waiting')} why={why(failed)} retry={reload} />
        : !value ? <Spinner />
        : !value.lockouts.length ? <p className="set-prose">{t('Nobody is waiting.')}</p>
        : value.lockouts.map((l, i) => {
          const who = l.name ?? l.address ?? t('A name that is no account’s')
          return (
            <Row key={`${l.name ?? ''} ${l.address ?? ''} ${i}`} label={<bdi>{who}</bdi>}
              desc={[tn('{count} wrong try', '{count} wrong tries', l.tries), t('Waiting since {time}', { time: at(l.since) }), t('Until {time}', { time: at(l.until) })].join(' · ')}>
              {lockoutChoice(l) && <Button size="sm" onClick={() => void one(l, who)} aria-label={t('Let {who} try again', { who })}>{t('Let try again')}</Button>}
            </Row>
          )
        })}
      <div className="app-pad"><Button size="sm" onClick={() => void clear()}>{t('Let everyone try again')}</Button></div>
    </Section>
  )
}
