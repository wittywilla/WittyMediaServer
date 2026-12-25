// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { Fragment, useState, type FormEvent, type ReactNode } from 'react'
import { t, tk, tn, tx } from '../../i18n'
import { IconPlus } from '../../icons'
import { Button, LinkButton } from '../../ui/Button'
import { Field, Input, Select, Switch } from '../../ui/Field'
import { Dialog, ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import {
  createAccount, deleteAccount, getContentFilters, setContentFilters, getLimits, getModuleSwitches, getRatings, getScreenTime, giveExtraTime, getBrowseFilters, getMyLimits, listGenres, LIMITS, listAccounts, listLibraries, listNewModuleSwitches, removePassword, resetPassword, resetTwoFactor, setLimits, setModuleSwitches, startLimitsAnew, updateAccount,
  type Account, type ContentFiltersChange, type LimitFeature, type Limits, type ModuleSwitches, type ModuleSwitchGroup, type Picture, type RatingGuide, type Role,
} from '../api/client.generated'
import { Failed } from '../api/http'
import { useChanges } from '../events'
import { useFormState, useReload } from '../forms'
import { PicturePicker, ProfilePicture } from '../profiles'
import { roleName } from '../roles'
import { useMe, useSession } from '../session'
import { LoadFailed, PageHead, Row, Section, Spinner, Tick } from '../ui/parts'
import { why } from '../words'
import { ActivityDialog } from '../people/Activity'
import { ExceptionRows } from '../people/Exceptions'
import { namesAny, type Exceptions } from '../people/titleRules'
import { Addresses } from './Addresses'
import { canLimit, canLimitStreaming, canManage, isGrownUp, passwordMin, rolesToAdd } from '../people/rules'
import { StreamDialog } from '../people/StreamLimits'
import { PickGrid } from '../people/PickGrid'
import { ContentFilterRows } from './server/ContentFilterRows'
import { AgeRows, ageName, AGE_LEVELS, ageOf, rulesOf, TimeRows, timeOf, type Age } from './limits'

type Doing = { is: 'add' } | { is: 'joins' | 'edit' | 'password' | 'filters' | 'limits' | 'time' | 'activity' | 'stream'; account: Account }

// Kids and guests may sign in with a tap, and are kept on their devices. Everyone but an administrator can be given limits;
// kids and guests start out with some.
const young = (role: Role) => role === 'kids' || role === 'guest'

// The people this person looks after: administrators look after everyone, an adult only the kids' accounts (and the server
// decides, so what it refuses is shown). What a role may not do isn't offered.
export function People() {
  const me = useMe()
  // The menu already keeps others out; this page holds on its own too, and asks the server nothing for them.
  if (!isGrownUp(me.role)) return <><PageHead title={t('People')} /><Section><p className="set-prose">{t('Ask whoever looks after your account.')}</p></Section></>
  return <PeopleList />
}

function PeopleList() {
  const { http } = useSession()
  const me = useMe()
  const { value, failed, reload } = useReload(() => listAccounts(http))
  useChanges(['accounts'], reload)
  const [doing, setDoing] = useState<Doing | null>(null)
  const accounts = value?.accounts
  const admin = me.role === 'admin'

  const remove = async (a: Account) => {
    if (!await ask({ title: t('Remove {name}?', { name: a.displayName || a.name }), body: t('Their account, what they’ve watched and everything else kept for it are deleted. This can’t be undone.'), confirm: t('Remove'), danger: true })) return
    try { await deleteAccount(http, a.id); reload(); toast(t('{name} removed', { name: a.displayName || a.name })) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  const resetCode = async (a: Account) => {
    const name = a.displayName || a.name
    if (!await ask({ title: t('Turn off {name}’s two-step sign-in?', { name }), body: t('For a lost phone and lost recovery codes. They’re signed out everywhere, and sign in with their password alone until they turn it on again.'), confirm: t('Turn it off'), danger: true })) return
    try { await resetTwoFactor(http, a.id); reload(); toast(t('Two-step sign-in is off for {name}', { name })) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  const tapOnly = async (a: Account) => {
    const name = a.displayName || a.name
    if (!await ask({ title: t('Take {name}’s password away?', { name }), body: t('They sign in with a tap on the home network, and can’t sign in away from home until they have a password again.'), confirm: t('Take it away') })) return
    try { await removePassword(http, a.id); reload(); toast(t('{name} signs in with a tap now', { name })) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }

  return (
    <>
      <PageHead title={t('People')} desc={admin ? t('Everyone with an account on this server.') : t('The kids’ accounts you look after, and your own.')}
        actions={<Button variant="primary" icon={<IconPlus />} onClick={() => setDoing({ is: 'add' })}>{admin ? t('Add a person') : t('Add a child')}</Button>} />
      {failed && !accounts ? <LoadFailed what={t('People')} why={why(failed)} retry={reload} />
        : !accounts ? <Spinner />
        : (
          <Section>
            {accounts.map((a) => {
              const mine = a.id === me.id
              const manage = canManage(me, a)
              const limit = canLimit(me, a)
              const name = a.displayName || a.name
              return (
                <Row key={a.id} label={<span className="app-person"><ProfilePicture who={a} />{name} <span className="set-pill">{roleName(a.role)}</span>{!a.hasPassword && <> <span className="set-pill">{t('Tap to sign in')}</span></>}{a.twoFactor && <> <span className="set-pill">{t('Two-step sign-in')}</span></>}{a.lastDay && <> <span className="set-pill">{a.lastDay < daysOn(0) ? t('Ended') : t('Last day {day}', { day: a.lastDay })}</span></>}{mine && <> <span className="set-pill live">{t('You')}</span></>}</span>}
                  desc={a.displayName ? t('Signs in as {name}', { name: a.name }) : undefined}>
                  {(manage || mine) && <Button size="sm" onClick={() => setDoing({ is: 'edit', account: a })} aria-label={t('Edit {name}', { name })}>{t('Edit')}</Button>}
                  {manage && !mine && <Button size="sm" onClick={() => setDoing({ is: 'password', account: a })} aria-label={t('New password for {name}', { name })}>{t('New password')}</Button>}
                  {manage && !mine && young(a.role) && a.hasPassword && <Button size="sm" onClick={() => void tapOnly(a)} aria-label={t('Take {name}’s password away', { name })}>{t('No password')}</Button>}
                  {admin && !mine && a.twoFactor && a.role !== 'admin' && <Button size="sm" onClick={() => void resetCode(a)} aria-label={t('Turn off {name}’s two-step sign-in', { name })}>{t('Reset two-step sign-in')}</Button>}
                  {limit && <Button size="sm" onClick={() => setDoing({ is: 'limits', account: a })} aria-label={t('Limits for {name}', { name })}>{t('Limits')}</Button>}
                  {manage && !mine && young(a.role) && <Button size="sm" onClick={() => setDoing({ is: 'filters', account: a })} aria-label={t('Content filters for {name}', { name })}>{t('Content filters')}</Button>}
                  {limit && <Button size="sm" onClick={() => setDoing({ is: 'time', account: a })} aria-label={t('More time today for {name}', { name })}>{t('More time today')}</Button>}
                  {limit && <Button size="sm" onClick={() => setDoing({ is: 'activity', account: a })} aria-label={t('What {name} watched', { name })}>{t('Report')}</Button>}
                  {canLimitStreaming(me, a) && <Button size="sm" onClick={() => setDoing({ is: 'stream', account: a })} aria-label={t('Streaming limits for {name}', { name })}>{t('Streaming')}</Button>}
                  {manage && !mine && <Button size="sm" onClick={() => void remove(a)} aria-label={t('Remove {name}', { name })}>{t('Remove')}</Button>}
                </Row>
              )
            })}
          </Section>
        )}
      {doing?.is === 'activity' && <ActivityDialog account={doing.account} close={() => setDoing(null)} />}
      {doing?.is === 'stream' && <StreamDialog account={doing.account} close={() => setDoing(null)} />}
      {doing?.is === 'add' && <AddDialog close={() => setDoing(null)} done={reload} added={(account) => setDoing({ is: 'joins', account })} />}
      {doing?.is === 'joins' && <JoinsDialog account={doing.account} close={() => setDoing(null)} limits={canLimit(me, doing.account) ? () => setDoing({ is: 'limits', account: doing.account }) : undefined} />}
      {doing?.is === 'edit' && <EditDialog account={doing.account} close={() => setDoing(null)} done={reload} />}
      {doing?.is === 'password' && <PasswordDialog account={doing.account} close={() => setDoing(null)} />}
      {doing?.is === 'time' && <TimeDialog account={doing.account} close={() => setDoing(null)} limits={() => setDoing({ is: 'limits', account: doing.account })} />}
      {doing?.is === 'filters' && <FiltersDialog account={doing.account} close={() => setDoing(null)} />}
      {doing?.is === 'limits' && <LimitsDialog account={doing.account} close={() => setDoing(null)} />}
    </>
  )
}

type Close = { close: () => void }
const Actions = ({ close, busy, submit }: { close: () => void; busy: boolean; submit: string }) => (
  <div className="actions app-actions">
    <Button variant="ghost" onClick={close}>{t('Cancel')}</Button>
    <Button type="submit" variant="primary" busy={busy}>{submit}</Button>
  </div>
)

// What each kind of account is, said where it's chosen. A kind a later server adds has no words here.
const ABOUT: Record<string, string> = {
  admin: tk('Can change everything on this server. Adding one asks for your password.'),
  adult: tk('A full account with its own password, and no limits unless you set some.'),
  kids: tk('Starts out safe for a child: at home only, with screen time and a bedtime. An adult can look after it.'),
  guest: tk('For visitors: fewer titles and no settings. Only administrators look after it.'),
}

/** What to tell somebody who was just added: where the server is, and what to sign in with. */
function JoinsDialog({ account, close, limits }: Close & { account: Account; limits?: () => void }) {
  const me = useMe()
  const name = account.displayName || account.name
  return (
    <Dialog title={t('How {name} gets in', { name })} size="sm" onClose={close}>
      {me.role === 'admin' ? <Addresses /> : <p>{t('Open this server on their device, as you do on yours.')}</p>}
      <p>{account.hasPassword
        ? t('There they sign in as {name}, with the password you chose.', { name: account.name })
        : t('There they tap {name}. It works on the home network only.', { name })}</p>
      <p className="muted">{t('An app on a TV or phone shows a code instead. Type that code under Connect a device.')}</p>
      {account.role === 'kids' && limits && <>
        <p>{t('{name} starts with these limits: at home only, 2 hours on school days and 3 hours at weekends, from 7:00 until 19:30 before a school day and 20:30 before the weekend.', { name })}</p>
        <p><Button size="sm" onClick={limits}>{t('Set limits')}</Button></p>
      </>}
      <div className="actions app-actions">
        <LinkButton to="/away" variant="ghost">{t('Connect a device')}</LinkButton>
        <Button variant="primary" onClick={close}>{t('Done')}</Button>
      </div>
    </Dialog>
  )
}

export function AddDialog({ close, done, added }: Close & { done: () => void; added?: (account: Account) => void }) {
  const { http } = useSession()
  const me = useMe()
  // An adult adds kids' accounts; an administrator any kind.
  const roles = rolesToAdd(me.role)
  const [name, setName] = useState('')
  const [shown, setShown] = useState('')
  const [password, setPassword] = useState('')
  const [role, setRole] = useState<Role>(roles[0] ?? 'kids')
  // The highest age it may see, for kids and guests: what the server starts them with, until another is chosen.
  const [age, setAge] = useState<string>()
  const startAge = role === 'guest' ? '13' : '7'
  const [show, setShow] = useState(false)
  const [picture, setPicture] = useState<Picture>()
  // Kids and guests may sign in with a tap at home, with no password.
  const [tap, setTap] = useState(false)
  const tapping = tap && young(role)
  // What modules add is off for a child until someone turns it on, so all of it is shown here.
  const switches = useReload(() => listNewModuleSwitches(http))
  const [switched, setSwitched] = useState<Record<string, boolean>>({})
  const f = useFormState<'name' | 'password'>()
  const min = passwordMin(role)

  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (f.busy) return
    const found: { name?: string; password?: string } = {}
    if (!name.trim()) found.name = t('Type a name to sign in with.')
    if (!tapping && password.length < min) found.password = t('The password needs at least {n} characters.', { n: min })
    if (!f.check(found)) return
    void f.send(['name', 'password'], async () => {
      const made = await createAccount(http, { name: name.trim(), ...(tapping ? {} : { password }), role, picture })
      setPassword('')
      // The account is there now. What goes on top of it is said apart when it can't be saved, and can be tried again from
      // the list: sending the form again would only say that the name is taken.
      try {
        if (shown.trim()) await updateAccount(http, made.id, { name: made.name, displayName: shown.trim(), picture })
        if (young(role) && age !== undefined && age !== startAge) {
          const { ages, ...others } = await getLimits(http, made.id)
          await setLimits(http, made.id, age === '' ? others : { ...others, ages: { age: Number(age), unrated: ages?.unrated ?? false } })
        }
        // Every one that was shown is decided on now, also those left off.
        const chosen = role === 'kids' ? (switches.value?.modules ?? []).flatMap((m) => m.switches).map((s) => ({ id: s.id, off: switched[s.id] ?? s.off })) : []
        if (chosen.length) await setModuleSwitches(http, made.id, { switches: chosen })
        toast(t('{name} added', { name: shown.trim() || made.name }))
      } catch (e) {
        toast(t('{name} was added, but not everything about it was saved: {why}', { name: made.name, why: why(e) }), { tone: 'danger' })
      }
      done()
      if (added) added({ ...made, displayName: shown.trim() || undefined }); else close()
    })
  }
  return (
    <Dialog title={me.role === 'admin' ? t('Add a person') : t('Add a child')} size="sm" onClose={close}>
      <form ref={f.form} className="ui-dialog-form" noValidate onSubmit={submit}>
        <Field label={t('Name to sign in with')} required error={f.problems.name}>
          <Input value={name} onChange={(e) => setName(e.target.value)} maxLength={LIMITS.NewAccount.name.maxLength} autoComplete="off" autoCapitalize="off" spellCheck={false} />
        </Field>
        <Field label={t('Name people see')} hint={t('Optional. Shown instead of the name to sign in with.')}>
          <Input value={shown} onChange={(e) => setShown(e.target.value)} maxLength={LIMITS.AccountInput.displayName.maxLength} autoComplete="off" />
        </Field>
        <Field label={t('What kind of account')} hint={tx(ABOUT[role])}>
          <Select value={role} disabled={roles.length === 1} onChange={(e) => { setRole(e.target.value); setAge(undefined) }} options={roles.map((r) => ({ value: r, label: roleName(r) }))} />
        </Field>
        {young(role) && <Field label={t('What may they watch?')} hint={t('By age rating. Everything else is under Limits once they are added.')}>
          <Select value={age ?? startAge} onChange={(e) => setAge(e.target.value)} options={[...AGE_LEVELS.map((a) => ({ value: String(a), label: ageName(a) })), { value: '', label: t('Everything') }]} />
        </Field>}
        {young(role) && <Tick checked={tap} onChange={setTap} title={t('No password')} text={t('Signs in with a tap on the home network, and not at all away from home.')} />}
        {!tapping && <>
          <Field label={t('Password')} required hint={young(role) ? t('Only whoever looks after them can change it.') : t('They can change it later.')} error={f.problems.password}>
            <Input type={show ? 'text' : 'password'} value={password} onChange={(e) => setPassword(e.target.value)} maxLength={LIMITS.NewAccount.password.maxLength} autoComplete="new-password" />
          </Field>
          <Tick checked={show} onChange={setShow} title={t('Show what I’m typing')} />
        </>}
        {role === 'kids' && switches.value?.modules.map((m) => <fieldset key={m.module} className="app-fieldset"><legend>{m.name}</legend>
          <ModuleTicks module={m} switched={switched} set={(id, off) => setSwitched((was) => ({ ...was, [id]: off }))} />
        </fieldset>)}
        {role === 'kids' && !switches.value && switches.failed != null && <LoadFailed what={t('The modules’ switches')} why={why(switches.failed)} retry={switches.reload} />}
        <PicturePicker value={picture} onChange={setPicture} />
        {f.failure && <div className="error" role="alert">{f.failure}</div>}
        <Actions close={close} busy={f.busy} submit={t('Add')} />
      </form>
    </Dialog>
  )
}

/** One module's own switches. */
function ModuleTicks({ module: m, switched, set }: { module: ModuleSwitchGroup; switched: Record<string, boolean>; set: (id: string, off: boolean) => void }) {
  return (
    <>
      {!m.enabled && <p className="muted">{t('This module is turned off now. What you choose holds once it is on.')}</p>}
      <div className="app-ticks" role="group" aria-label={t('What this account can do in {module}', { module: m.name })}>
        {m.switches.map((s) => <Tick key={s.id} checked={!(switched[s.id] ?? s.off)} title={s.label}
          text={!s.new ? undefined : s.off ? t('New. It is off until you turn it on.') : t('New. It is on until you turn it off.')}
          onChange={(on) => set(s.id, !on)} />)}
      </div>
    </>
  )
}

function EditDialog({ account, close, done }: Close & { account: Account; done: () => void }) {
  const { http, refresh } = useSession()
  const me = useMe()
  const [name, setName] = useState(account.name)
  const [shown, setShown] = useState(account.displayName ?? '')
  const [picture, setPicture] = useState(account.picture)
  const f = useFormState<'name' | 'displayName'>()

  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (f.busy) return
    if (!f.check(name.trim() ? {} : { name: t('Type a name to sign in with.') })) return
    void f.send(['name', 'displayName'], async () => {
      // Left out means there is none.
      await updateAccount(http, account.id, { name: name.trim(), ...(shown.trim() ? { displayName: shown.trim() } : {}), picture })
      done()
      if (account.id === me.id) await refresh()
      close()
    })
  }
  return (
    <Dialog title={t('Edit {name}', { name: account.displayName || account.name })} size="sm" onClose={close}>
      <form ref={f.form} className="ui-dialog-form" noValidate onSubmit={submit}>
        <Field label={t('Name to sign in with')} required error={f.problems.name}>
          <Input value={name} onChange={(e) => setName(e.target.value)} maxLength={LIMITS.AccountInput.name.maxLength} autoComplete="off" autoCapitalize="off" spellCheck={false} />
        </Field>
        <Field label={t('Name people see')} hint={t('Optional. Shown instead of the name to sign in with.')} error={f.problems.displayName}>
          <Input value={shown} onChange={(e) => setShown(e.target.value)} maxLength={LIMITS.AccountInput.displayName.maxLength} autoComplete="off" />
        </Field>
        <PicturePicker value={picture} onChange={setPicture} />
        {f.failure && <div className="error" role="alert">{f.failure}</div>}
        <Actions close={close} busy={f.busy} submit={t('Save')} />
      </form>
    </Dialog>
  )
}

function PasswordDialog({ account, close }: Close & { account: Account }) {
  const { http } = useSession()
  const [password, setPassword] = useState('')
  const [again, setAgain] = useState('')
  const [show, setShow] = useState(false)
  const f = useFormState<'password' | 'again'>()
  const min = passwordMin(account.role)

  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (f.busy) return
    const found: { password?: string; again?: string } = {}
    if (password.length < min) found.password = t('The password needs at least {n} characters.', { n: min })
    else if (password !== again) found.again = t('The two passwords are different. Type it again.')
    if (!f.check(found)) return
    // Another administrator's asks for this person's own password first (confirm_needed), on its own.
    void f.send(['password'], async () => {
      await resetPassword(http, account.id, { password })
      setPassword(''); setAgain('')
      close(); toast(t('New password saved for {name}. They’re signed out on their devices.', { name: account.displayName || account.name }))
    })
  }
  const type = show ? 'text' : 'password'
  return (
    <Dialog title={t('New password for {name}', { name: account.displayName || account.name })} size="sm" onClose={close} description={t('For someone who forgot theirs. They are signed out everywhere.')}>
      <form ref={f.form} className="ui-dialog-form" noValidate onSubmit={submit}>
        <Field label={t('New password')} required error={f.problems.password}>
          <Input type={type} value={password} onChange={(e) => setPassword(e.target.value)} maxLength={LIMITS.PasswordReset.password.maxLength} autoComplete="new-password" />
        </Field>
        <Field label={t('Type it again')} required error={f.problems.again}>
          <Input type={type} value={again} onChange={(e) => setAgain(e.target.value)} maxLength={LIMITS.PasswordReset.password.maxLength} autoComplete="new-password" />
        </Field>
        <Tick checked={show} onChange={setShow} title={t('Show what I’m typing')} />
        {f.failure && <div className="error" role="alert">{f.failure}</div>}
        <Actions close={close} busy={f.busy} submit={t('Change password')} />
      </form>
    </Dialog>
  )
}

// ---------------------------------------------------------------- screen time

const spent = (seconds: number) => { const m = Math.round(seconds / 60), h = Math.floor(m / 60); return h ? t('{h} h {m} min', { h, m: m % 60 }) : t('{m} min', { m }) }

// What an account has used of today, and more time for today.
function TimeDialog({ account, close, limits }: Close & { account: Account; limits: () => void }) {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => getScreenTime(http, account.id))
  const [busy, setBusy] = useState(0)
  const name = account.displayName || account.name
  const more = async (minutes: number) => {
    setBusy(minutes)
    try { await giveExtraTime(http, account.id, { minutes }); reload(); toast(t('{name} has {n} more minutes today', { name, n: minutes })) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(0) }
  }
  return (
    <Dialog title={t('More time today for {name}', { name })} size="sm" onClose={close}>
      {failed && !value ? <LoadFailed what={t('More time today')} why={why(failed)} retry={reload} /> : !value ? <Spinner /> : <>
        <dl className="app-facts">
          <div><dt>{t('Used today')}</dt><dd>{spent(value.usedSeconds)}</dd></div>
          <div><dt>{t('Allowed today')}</dt><dd>{value.allowanceSeconds === undefined ? t('No limit') : spent(value.allowanceSeconds)}</dd></div>
          {value.extraSeconds > 0 && <div><dt>{t('Extra time given today')}</dt><dd>{spent(value.extraSeconds)}</dd></div>}
        </dl>
        {!value.allowed && value.message && <p role="status">{value.message}</p>}
        <div className="app-times" role="group" aria-label={t('More time today')}>
          {[15, 30, 60].map((n) => <Button key={n} busy={busy === n} disabled={!!busy} onClick={() => void more(n)}>{t('{n} more minutes', { n })}</Button>)}
        </div>
        <p className="muted">{t('To change daily time or bedtime, open Limits.')}</p>
        <p><Button size="sm" onClick={limits}>{t('Open Limits')}</Button></p>
      </>}
    </Dialog>
  )
}

// ---------------------------------------------------------------- limits

const FEATURES: { feature: LimitFeature; title: () => string; text: () => string }[] = [
  { feature: 'games', title: () => t('Games'), text: () => t('Play games. Off hides them too.') },
  { feature: 'recordings', title: () => t('Recording'), text: () => t('Record live TV.') },
  { feature: 'downloads', title: () => t('Downloads'), text: () => t('Keep a copy of a file.') },
  { feature: 'sharing', title: () => t('Share links'), text: () => t('Make links others can open.') },
  { feature: 'comments', title: () => t('Comments'), text: () => t('See comments, and write them.') },
  { feature: 'watchParties', title: () => t('Watch parties'), text: () => t('Start and join them.') },
  { feature: 'remoteControl', title: () => t('Play on other devices'), text: () => t('Steer other devices. Others can still play on this account’s.') },
  { feature: 'away', title: () => t('Away from home'), text: () => t('Use the server from outside the home network.') },
  { feature: 'editProfile', title: () => t('Change its name and picture'), text: () => t('Off, only whoever looks after it can.') },
  { feature: 'editLayout', title: () => t('Rearrange pages'), text: () => t('Change the order of rows and hide them, for itself.') },
  { feature: 'activity', title: () => t('Own watch history'), text: () => t('See what it watched, and its year in review.') },
]

// The kinds of title that can have an age limit of their own, as different boards rate them.
const KINDS = [
  { kind: 'film', title: tk('A separate limit for movies'), text: tk('Home videos too.') },
  { kind: 'tv', title: tk('A separate limit for TV shows'), text: tk('Where TV is rated apart from movies.') },
  { kind: 'game', title: tk('A separate limit for games'), text: tk('Game ratings follow their own ages.') },
  { kind: 'music', title: tk('A separate limit for music'), text: tk('Most songs have no rating, so music can have a limit of its own.') },
  { kind: 'book', title: tk('A separate limit for books'), text: tk('Few books have a rating.') },
] as const
type Kind = (typeof KINDS)[number]['kind']

// What an account may see: its age ratings, separate ones for single kinds of title, which libraries, genres and tags. What
// the person doesn't change goes back as it was, so a limit this page doesn't show isn't lost.
/** A Kids or Guest profile's content filters, which only whoever looks after it chooses. Each change is saved at once. */
function FiltersDialog({ account, close }: Close & { account: Account }) {
  const { http } = useSession()
  const { value, failed, reload, set } = useReload(() => getContentFilters(http, account.id))
  const name = account.displayName || account.name
  const change = async (c: ContentFiltersChange) => {
    try { set(await setContentFilters(http, account.id, c)) } catch (e) { toast(why(e), { tone: 'danger' }); reload() }
  }
  return (
    <Dialog title={t('Content filters for {name}', { name })} size="wide" className="set-modal" onClose={close} description={t('What to do about parts of a video. Titles only have these when their .wittyinfo file marks them. {name} can’t change this.', { name })}>
      {value ? <ContentFilterRows value={value} change={(c) => void change(c)} /> : failed ? <LoadFailed what={t('Content filters')} why={why(failed)} retry={reload} /> : <Spinner />}
    </Dialog>
  )
}

function LimitsDialog({ account, close }: Close & { account: Account }) {
  const { http } = useSession()
  const loaded = useReload(() => getLimits(http, account.id))
  const libraries = useReload(() => listLibraries(http))
  const switches = useReload(() => getModuleSwitches(http, account.id))
  // Only explains the ages, so the page does without when it can't be read.
  const ratings = useReload(() => getRatings(http))
  // The genres and tags there are, to tick. Without them they can still be typed.
  const titled = useReload(() => listGenres(http))
  const filters = useReload(() => getBrowseFilters(http))
  // Whether there is a parents' PIN, which keeping an account on its devices goes by. Not known is as not set.
  const mine = useReload(() => getMyLimits(http))
  const name = account.displayName || account.name
  // The modules' switches are saved apart, so the other limits can be changed when those can't be read.
  const ready = loaded.value && libraries.value && (switches.value || switches.failed)
  return (
    <Dialog title={t('Limits for {name}', { name })} size="wide" className="set-modal" onClose={close} description={t('What {name} can see. Anything outside these limits doesn’t exist for them: not in lists, searches or counts.', { name })}>
      {loaded.failed instanceof Failed && loaded.failed.code === 'limits_unreadable'
        ? <StartAnew account={account} name={name} close={close} done={() => { loaded.reload(); switches.reload() }} />
        : loaded.failed ? <LoadFailed what={t('Limits')} why={why(loaded.failed)} retry={loaded.reload} />
        : libraries.failed && !libraries.value ? <LoadFailed what={t('Your libraries')} why={why(libraries.failed)} retry={libraries.reload} />
        : !ready ? <Spinner />
        : <LimitsForm account={account} guide={ratings.value ?? undefined} genres={(titled.value?.genres ?? []).map((g) => g.name)} tags={(filters.value?.tags ?? []).map((x) => x.value)} pinSet={mine.value?.parentsPinSet === true} base={loaded.value!} switches={switches.value ?? undefined} noSwitches={switches.value ? undefined : <LoadFailed what={t('The modules’ switches')} why={why(switches.failed)} retry={switches.reload} />} libraries={libraries.value!.libraries.map((l) => ({ id: l.id, name: l.name }))} close={close} />}
    </Dialog>
  )
}

// Limits that can't be read: everything is refused for the account until someone says plainly to start them anew. The
// server gives it strict ones, never none, and the form then opens with those.
function StartAnew({ account, name, close, done }: Close & { account: Account; name: string; done: () => void }) {
  const { http } = useSession()
  const f = useFormState<never>()
  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (f.busy) return
    void f.send([], async () => { await startLimitsAnew(http, account.id); toast(t('New limits are set. Look through them now.')); done() })
  }
  return (
    <form ref={f.form} className="ui-dialog-form" noValidate onSubmit={submit}>
      <p>{t('The limits saved for {name} can’t be read, so everything is refused for this profile.', { name })}</p>
      <p>{t('Starting anew gives it strict limits, with every switch of the modules turned off. You can change them right after. What it was limited to before is gone.')}</p>
      {f.failure && <div className="error" role="alert">{f.failure}</div>}
      <Actions close={close} busy={f.busy} submit={t('Start the limits anew')} />
    </form>
  )
}

// The day so many days from now, as a date field writes it.
const daysOn = (days: number) => { const d = new Date(); d.setDate(d.getDate() + days); return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}` }

// `noSwitches` says why the modules' switches aren't here, when they couldn't be read: nothing is said of them to the server then.
function LimitsForm({ account, guide, genres, tags: knownTags, pinSet, base, switches, noSwitches, libraries, close }: Close & { account: Account; guide?: RatingGuide; genres: string[]; tags: string[]; pinSet: boolean; base: Limits; switches?: ModuleSwitches; noSwitches?: ReactNode; libraries: { id: string; name: string }[] }) {
  const { http } = useSession()
  const [ages, setAges] = useState(ageOf(base.ages, false))
  // Songs have almost no rating, so a limit for music lets them through unless told not to.
  const [apart, setApart] = useState(() => Object.fromEntries(KINDS.map(({ kind }) => [kind, ageOf(base.kinds?.[kind], kind === 'music')])) as Record<Kind, Age>)
  const [only, setOnly] = useState(base.libraryIds !== undefined)
  const [chosen, setChosen] = useState(new Set(base.libraryIds ?? []))
  const [onlyGenres, setOnlyGenres] = useState(!!base.onlyGenres?.length)
  const [wanted, setWanted] = useState(base.onlyGenres ?? [])
  const [blockedOn, setBlockedOn] = useState(!!base.blockedGenres?.length)
  const [never, setNever] = useState(base.blockedGenres ?? [])
  const [tagsOn, setTagsOn] = useState(!!base.blockedTags?.length)
  const [tags, setTags] = useState(base.blockedTags ?? [])
  const [kept, setKept] = useState(!!base.keptOnDevice)
  const [ends, setEnds] = useState(!!base.lastDay)
  const [lastDay, setLastDay] = useState(base.lastDay ?? daysOn(7))
  const [time, setTime] = useState(timeOf(base.time))
  const [off, setOff] = useState(new Set<LimitFeature>(base.off ?? []))
  // Only what was changed here: the switches themselves may be read again while the form is open.
  const [switched, setSwitched] = useState<Record<string, boolean>>({})
  const [channelsLimited, setChannelsLimited] = useState(!!base.channels)
  const [channels, setChannels] = useState(base.channels ?? { library: true, tuner: true })
  const [exceptions, setExceptions] = useState<Exceptions>({ allowed: base.allowed ?? {}, blocked: base.blocked ?? {} })
  const f = useFormState<'onlyGenres' | 'blockedGenres' | 'blockedTags' | 'libraryIds' | 'time' | 'lastDay'>()

  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (f.busy) return
    const found: { onlyGenres?: string; blockedGenres?: string; blockedTags?: string; time?: string; lastDay?: string } = {}
    const rules = rulesOf(time)
    if (!rules) found.time = t('Minutes a day are a whole number from 0 to 1440.')
    if (onlyGenres && !wanted.length) found.onlyGenres = t('Choose at least one genre, or turn this off.')
    else if (wanted.length > LIMITS.Limits.onlyGenres.maxItems) found.onlyGenres = tn('At most {count} genre.', 'At most {count} genres.', LIMITS.Limits.onlyGenres.maxItems)
    if (blockedOn && never.length > LIMITS.Limits.blockedGenres.maxItems) found.blockedGenres = tn('At most {count} genre.', 'At most {count} genres.', LIMITS.Limits.blockedGenres.maxItems)
    if (tagsOn && tags.length > LIMITS.Limits.blockedTags.maxItems) found.blockedTags = tn('At most {count} tag.', 'At most {count} tags.', LIMITS.Limits.blockedTags.maxItems)
    if (ends && !lastDay) found.lastDay = t('Choose the last day, or turn this off.')
    if (!f.check(found)) return
    // The whole object goes, as the server replaces the limits: start from what it said, change only what this form shows.
    const next: Limits = { ...base }
    const age = (a: Age) => ({ age: Number(a.age), unrated: a.unrated })
    if (ages.on) next.ages = age(ages); else delete next.ages
    const kinds = { ...next.kinds }
    for (const { kind } of KINDS) if (apart[kind].on) kinds[kind] = age(apart[kind]); else delete kinds[kind]
    if (Object.keys(kinds).length) next.kinds = kinds; else delete next.kinds
    // Libraries that no longer exist are dropped, and the order stays the server's.
    if (only) next.libraryIds = libraries.filter((l) => chosen.has(l.id)).map((l) => l.id); else delete next.libraryIds
    if (onlyGenres) next.onlyGenres = wanted; else delete next.onlyGenres
    if (blockedOn && never.length) next.blockedGenres = never; else delete next.blockedGenres
    if (tagsOn && tags.length) next.blockedTags = tags; else delete next.blockedTags
    if (kept) next.keptOnDevice = true; else delete next.keptOnDevice
    if (ends) next.lastDay = lastDay; else delete next.lastDay
    if (rules && Object.keys(rules).length) next.time = rules; else delete next.time
    // One this page has no tick for stays off.
    if (off.size) next.off = [...off]; else delete next.off
    if (channelsLimited) next.channels = channels; else delete next.channels
    if (namesAny(exceptions.allowed)) next.allowed = exceptions.allowed; else delete next.allowed
    if (namesAny(exceptions.blocked)) next.blocked = exceptions.blocked; else delete next.blocked
    void f.send(['onlyGenres', 'blockedGenres', 'blockedTags', 'libraryIds', 'time', 'lastDay'], async () => {
      // Every switch that was shown is named, so none of them is new the next time. First, so that a refusal leaves them as they were.
      const chosen = (switches?.modules ?? []).flatMap((m) => m.switches).map((s) => ({ id: s.id, off: switched[s.id] ?? s.off }))
      if (chosen.length) await setModuleSwitches(http, account.id, { switches: chosen })
      await setLimits(http, account.id, next)
      close(); toast(t('Limits saved'))
    })
  }
  const toggle = (id: string, on: boolean) => setChosen((was) => { const now = new Set(was); if (on) now.add(id); else now.delete(id); return now })
  const group = (title: ReactNode, children: ReactNode) => <fieldset className="app-fieldset"><legend>{title}</legend>{children}</fieldset>

  return (
    <form ref={f.form} className="ui-dialog-form" noValidate onSubmit={submit}>
      {group(t('Age rating'), <>
        <AgeRows title={t('Limit by age rating')} desc={t('Hides titles rated for an older age.')} value={ages} set={setAges} guide={guide} kinds={['film', 'tv', 'game', 'book']} />
        {KINDS.map((k) => <AgeRows key={k.kind} title={tx(k.title)} desc={tx(k.text)} value={apart[k.kind]} set={(a) => setApart((was) => ({ ...was, [k.kind]: a }))} guide={guide} kinds={[k.kind]} />)}
      </>)}
      {group(t('Libraries'), <>
        <Row label={t('Only some libraries')} desc={t('Off, every library can be opened. On, only the ones ticked, and none if none is.')}>
          <Switch label={t('Only some libraries')} checked={only} onChange={setOnly} />
        </Row>
        {only && (libraries.length
          ? <div className="app-ticks" role="group" aria-label={t('Libraries this account may open')}>{libraries.map((l) => <Tick key={l.id} checked={chosen.has(l.id)} onChange={(on) => toggle(l.id, on)} title={l.name} />)}</div>
          : <p className="muted">{t('There are no libraries yet.')}</p>)}
      </>)}
      {group(t('Genres and tags'), <>
        <Row label={t('Only these genres')} desc={t('Only titles with one of them can be seen.')}><Switch label={t('Only these genres')} checked={onlyGenres} onChange={setOnlyGenres} /></Row>
        {onlyGenres && <PickGrid label={t('Genres to allow')} addLabel={t('Another genre')} known={genres} chosen={wanted} set={setWanted} error={f.problems.onlyGenres} />}
        <Row label={t('Never these genres')} desc={t('Titles with any of them are hidden.')}><Switch label={t('Never these genres')} checked={blockedOn} onChange={setBlockedOn} /></Row>
        {blockedOn && <PickGrid label={t('Genres to hide')} addLabel={t('Another genre')} known={genres} chosen={never} set={setNever} error={f.problems.blockedGenres} />}
        <Row label={t('Never these tags')} desc={t('Videos with any of these tags are hidden.')}><Switch label={t('Never these tags')} checked={tagsOn} onChange={setTagsOn} /></Row>
        {tagsOn && <PickGrid label={t('Tags to hide')} addLabel={t('Another tag')} known={knownTags} chosen={tags} set={setTags} error={f.problems.blockedTags} />}
      </>)}
      {group(t('Exceptions'), <ExceptionRows value={exceptions} set={setExceptions} />)}
      {group(t('Screen time'), <TimeRows value={time} set={setTime} problem={f.problems.time} />)}
      {group(t('What it can do'), <div className="app-ticks" role="group" aria-label={t('What this account can do')}>
        {FEATURES.map((x) => <Tick key={x.feature} checked={!off.has(x.feature)} title={x.title()} text={x.text()}
          onChange={(on) => setOff((was) => { const now = new Set(was); if (on) now.delete(x.feature); else now.add(x.feature); return now })} />)}
      </div>)}
      {group(t('Live TV'), <>
        <Row label={t('Live TV')} desc={t('Off, no channel can be watched.')}>
          <Switch label={t('Live TV')} checked={!channelsLimited || channels.library || channels.tuner}
            onChange={(on) => { setChannelsLimited(!on); setChannels(on ? { library: true, tuner: true } : { library: false, tuner: false }) }} />
        </Row>
        {(!channelsLimited || channels.library || channels.tuner) && <div className="app-ticks" role="group" aria-label={t('Channels this account may watch')}>
          <Tick checked={!channelsLimited || channels.library} title={t('Channels made from libraries')} text={t('The server’s own channels.')}
            onChange={(library) => { const next = { library, tuner: !channelsLimited || channels.tuner }; setChannels(next); setChannelsLimited(!(next.library && next.tuner)) }} />
          <Tick checked={!channelsLimited || channels.tuner} title={t('Antenna, cable and IPTV channels')} text={t('Broadcast and streamed TV.')}
            onChange={(tuner) => { const next = { library: !channelsLimited || channels.library, tuner }; setChannels(next); setChannelsLimited(!(next.library && next.tuner)) }} />
        </div>}
      </>)}
      {switches?.modules.map((m) => <Fragment key={m.module}>{group(m.name,
        <ModuleTicks module={m} switched={switched} set={(id, off) => setSwitched((was) => ({ ...was, [id]: off }))} />)}</Fragment>)}
      {!!switches?.gone.length && group(t('Modules that aren’t installed'),
        <p className="muted">{tn('{count} switch stays off for when its module is installed again.', '{count} switches stay off for when their modules are installed again.', switches.gone.length)}</p>)}
      {noSwitches}
      {group(t('How long it lasts'), <>
        <Row label={t('End by itself')} desc={t('After its last day it is signed out everywhere and can’t sign in, until you move the day.')}>
          <Switch label={t('End by itself')} checked={ends} onChange={setEnds} />
        </Row>
        {ends && <Field label={t('Last day')} error={f.problems.lastDay}><Input type="date" value={lastDay} onChange={(e) => setLastDay(e.target.value)} /></Field>}
      </>)}
      {young(account.role) && group(t('Devices'), <>
        <Row label={t('Ask for the parents’ PIN to leave this profile')} desc={pinSet ? t('Signing out, or switching to another account, takes the parents’ PIN.') : t('Set a parents’ PIN in General first.')}>
          <Switch label={t('Ask for the parents’ PIN to leave this profile')} checked={kept} disabled={!pinSet && !kept} onChange={setKept} />
        </Row>
      </>)}
      {f.failure && <div className="error" role="alert">{f.failure}</div>}
      <Actions close={close} busy={f.busy} submit={t('Save limits')} />
    </form>
  )
}
