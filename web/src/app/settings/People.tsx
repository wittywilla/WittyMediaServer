// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState, type FormEvent, type ReactNode } from 'react'
import { t, tn } from '../../i18n'
import { IconPlus } from '../../icons'
import { Button } from '../../ui/Button'
import { Field, Input, Select, Switch, Textarea } from '../../ui/Field'
import { Dialog, ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import {
  createAccount, deleteAccount, getLimits, getScreenTime, giveExtraTime, LIMITS, listAccounts, listLibraries, removePassword, resetPassword, resetTwoFactor, setLimits, updateAccount,
  type Account, type LimitFeature, type Limits, type Picture, type Role,
} from '../api/client.generated'
import { useChanges } from '../events'
import { useFormState, useReload } from '../forms'
import { PicturePicker, ProfilePicture } from '../profiles'
import { roleName } from '../roles'
import { useMe, useSession } from '../session'
import { LoadFailed, PageHead, Row, Section, Spinner, Tick } from '../ui/parts'
import { why } from '../words'

type Doing = { is: 'add' } | { is: 'edit' | 'password' | 'limits' | 'time'; account: Account }

// Kids and guests are limited; administrators can't be, and adults have none of their own.
const limited = (a: Account) => a.role === 'kids' || a.role === 'guest'

// The people this person looks after: administrators look after everyone, an adult only the kids' accounts (and the server
// decides, so what it refuses is shown). What a role may not do isn't offered.
export function People() {
  const { http } = useSession()
  const me = useMe()
  const { value, failed, reload } = useReload(() => listAccounts(http))
  useChanges(['accounts'], reload)
  const [doing, setDoing] = useState<Doing | null>(null)
  const accounts = value?.accounts
  const admin = me.role === 'admin'

  const remove = async (a: Account) => {
    if (!await ask({ title: t('Remove {name}?', { name: a.displayName || a.name }), body: t('Their account and everything kept for it are deleted. This can’t be undone.'), confirm: t('Remove'), danger: true })) return
    try { await deleteAccount(http, a.id); reload(); toast(t('{name} removed', { name: a.displayName || a.name })) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  const resetCode = async (a: Account) => {
    const name = a.displayName || a.name
    if (!await ask({ title: t('Turn off {name}’s two-factor sign-in?', { name }), body: t('For a lost phone and lost recovery codes. They’re signed out everywhere, and sign in with their password alone until they turn it on again.'), confirm: t('Turn it off'), danger: true })) return
    try { await resetTwoFactor(http, a.id); reload(); toast(t('Two-factor sign-in is off for {name}', { name })) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  const tapOnly = async (a: Account) => {
    const name = a.displayName || a.name
    if (!await ask({ title: t('Take {name}’s password away?', { name }), body: t('They sign in with a tap on the home network, and can’t sign in away from home until they have a password again.'), confirm: t('Take it away') })) return
    try { await removePassword(http, a.id); reload(); toast(t('{name} signs in with a tap now', { name })) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }

  return (
    <>
      <PageHead title={t('People')} desc={admin ? t('Everyone with an account on this server.') : t('The kids’ accounts you look after, and your own.')}
        actions={<Button variant="primary" icon={<IconPlus />} onClick={() => setDoing({ is: 'add' })}>{t('Add a profile')}</Button>} />
      {failed && !accounts ? <LoadFailed what={t('People')} why={why(failed)} retry={reload} />
        : !accounts ? <Spinner />
        : (
          <Section>
            {accounts.map((a) => {
              const mine = a.id === me.id
              const manage = admin || (me.role === 'adult' && a.role === 'kids')
              const name = a.displayName || a.name
              return (
                <Row key={a.id} label={<span className="app-person"><ProfilePicture who={a} />{name} <span className="set-pill">{roleName(a.role)}</span>{!a.hasPassword && <> <span className="set-pill">{t('Tap to sign in')}</span></>}{a.twoFactor && <> <span className="set-pill">{t('Two-factor')}</span></>}{mine && <> <span className="set-pill live">{t('You')}</span></>}</span>}
                  desc={a.displayName ? t('Signs in as {name}', { name: a.name }) : undefined}>
                  {(manage || mine) && <Button size="sm" onClick={() => setDoing({ is: 'edit', account: a })} aria-label={t('Edit {name}', { name })}>{t('Edit')}</Button>}
                  {manage && !mine && <Button size="sm" onClick={() => setDoing({ is: 'password', account: a })} aria-label={t('New password for {name}', { name })}>{t('New password')}</Button>}
                  {manage && !mine && limited(a) && a.hasPassword && <Button size="sm" onClick={() => void tapOnly(a)} aria-label={t('Take {name}’s password away', { name })}>{t('No password')}</Button>}
                  {admin && !mine && a.twoFactor && a.role !== 'admin' && <Button size="sm" onClick={() => void resetCode(a)} aria-label={t('Turn off {name}’s two-factor sign-in', { name })}>{t('Reset two-factor')}</Button>}
                  {manage && !mine && limited(a) && <Button size="sm" onClick={() => setDoing({ is: 'limits', account: a })} aria-label={t('Limits for {name}', { name })}>{t('Limits')}</Button>}
                  {manage && !mine && limited(a) && <Button size="sm" onClick={() => setDoing({ is: 'time', account: a })} aria-label={t('Screen time for {name}', { name })}>{t('Screen time')}</Button>}
                  {manage && !mine && <Button size="sm" onClick={() => void remove(a)} aria-label={t('Remove {name}', { name })}>{t('Remove')}</Button>}
                </Row>
              )
            })}
          </Section>
        )}
      {doing?.is === 'add' && <AddDialog close={() => setDoing(null)} done={reload} />}
      {doing?.is === 'edit' && <EditDialog account={doing.account} close={() => setDoing(null)} done={reload} />}
      {doing?.is === 'password' && <PasswordDialog account={doing.account} close={() => setDoing(null)} />}
      {doing?.is === 'time' && <TimeDialog account={doing.account} close={() => setDoing(null)} />}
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

function AddDialog({ close, done }: Close & { done: () => void }) {
  const { http } = useSession()
  const me = useMe()
  // An adult adds kids' accounts; an administrator any kind.
  const roles: Role[] = me.role === 'admin' ? ['kids', 'adult', 'guest', 'admin'] : ['kids']
  const [name, setName] = useState('')
  const [password, setPassword] = useState('')
  const [role, setRole] = useState<Role>(roles[0])
  const [show, setShow] = useState(false)
  const [picture, setPicture] = useState<Picture>()
  // Kids and guests may sign in with a tap at home, with no password.
  const [tap, setTap] = useState(false)
  const tapping = tap && (role === 'kids' || role === 'guest')
  const f = useFormState<'name' | 'password'>()
  const min = LIMITS.NewAccount.password.minLength

  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (f.busy) return
    const found: { name?: string; password?: string } = {}
    if (!name.trim()) found.name = t('Type a name to sign in with.')
    if (!tapping && password.length < min) found.password = t('Your password needs at least {n} characters.', { n: min })
    if (!f.check(found)) return
    void f.send(['name', 'password'], async () => {
      await createAccount(http, { name: name.trim(), ...(tapping ? {} : { password }), role, picture })
      setPassword('')
      done(); close(); toast(t('{name} added', { name: name.trim() }))
    })
  }
  return (
    <Dialog title={t('Add a profile')} size="sm" onClose={close}>
      <form ref={f.form} className="ui-dialog-form" noValidate onSubmit={submit}>
        <Field label={t('Name to sign in with')} required error={f.problems.name}>
          <Input value={name} onChange={(e) => setName(e.target.value)} maxLength={LIMITS.NewAccount.name.maxLength} autoComplete="off" autoCapitalize="off" spellCheck={false} />
        </Field>
        <Field label={t('What kind of account')} hint={role === 'kids' || role === 'guest' ? t('You can limit what it can watch once it is added.') : undefined}>
          <Select value={role} disabled={roles.length === 1} onChange={(e) => setRole(e.target.value)} options={roles.map((r) => ({ value: r, label: roleName(r) }))} />
        </Field>
        {(role === 'kids' || role === 'guest') && <Tick checked={tap} onChange={setTap} title={t('No password')} text={t('Signs in with a tap on the home network, and not at all away from home.')} />}
        {!tapping && <>
          <Field label={t('Password')} required hint={t('Whoever it is for can change it later.')} error={f.problems.password}>
            <Input type={show ? 'text' : 'password'} value={password} onChange={(e) => setPassword(e.target.value)} maxLength={LIMITS.NewAccount.password.maxLength} autoComplete="new-password" />
          </Field>
          <Tick checked={show} onChange={setShow} title={t('Show what I’m typing')} />
        </>}
        <PicturePicker value={picture} onChange={setPicture} />
        {f.failure && <div className="error" role="alert">{f.failure}</div>}
        <Actions close={close} busy={f.busy} submit={t('Add')} />
      </form>
    </Dialog>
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
  const min = LIMITS.PasswordReset.password.minLength

  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (f.busy) return
    const found: { password?: string; again?: string } = {}
    if (password.length < min) found.password = t('Your password needs at least {n} characters.', { n: min })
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

// What a kids' or guest account has used of today, and more time for today.
function TimeDialog({ account, close }: Close & { account: Account }) {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => getScreenTime(http, account.id))
  const [busy, setBusy] = useState(0)
  const name = account.displayName || account.name
  const more = async (minutes: number) => {
    setBusy(minutes)
    try { await giveExtraTime(http, account.id, { minutes }); reload(); toast(t('{name} has {n} more minutes today', { name, n: minutes })) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(0) }
  }
  return (
    <Dialog title={t('Screen time for {name}', { name })} size="sm" onClose={close}>
      {failed && !value ? <LoadFailed what={t('Screen time')} why={why(failed)} retry={reload} /> : !value ? <Spinner /> : <>
        <dl className="app-facts">
          <div><dt>{t('Used today')}</dt><dd>{spent(value.usedSeconds)}</dd></div>
          <div><dt>{t('Allowed today')}</dt><dd>{value.allowanceSeconds === undefined ? t('No limit') : spent(value.allowanceSeconds)}</dd></div>
          {value.extraSeconds > 0 && <div><dt>{t('Extra time given today')}</dt><dd>{spent(value.extraSeconds)}</dd></div>}
        </dl>
        {!value.allowed && value.message && <p role="status">{value.message}</p>}
        <div className="app-times" role="group" aria-label={t('More time today')}>
          {[15, 30, 60].map((n) => <Button key={n} busy={busy === n} disabled={!!busy} onClick={() => void more(n)}>{t('{n} more minutes', { n })}</Button>)}
        </div>
      </>}
    </Dialog>
  )
}

// ---------------------------------------------------------------- limits

type Age = { on: boolean; age: string; unrated: boolean }
const AGES = Array.from({ length: LIMITS.AgeLimit.age.maximum - LIMITS.AgeLimit.age.minimum + 1 }, (_, i) => String(i + LIMITS.AgeLimit.age.minimum))
const ageOf = (limit: Limits['ages'], unrated: boolean): Age => ({ on: !!limit, age: String(limit?.age ?? 12), unrated: limit?.unrated ?? unrated })
const linesOf = (text: string) => [...new Set(text.split(/\r?\n|,/).map((line) => line.trim()).filter(Boolean))]

// An age limit: whether there is one, the highest age, and whether titles with no rating pass.
function AgeRows({ title, desc, value, set }: { title: string; desc: string; value: Age; set: (a: Age) => void }) {
  return (
    <>
      <Row label={title} desc={desc}><Switch label={title} checked={value.on} onChange={(on) => set({ ...value, on })} /></Row>
      {value.on && (
        <>
          <Row label={t('Highest age rating')} desc={t('A rating for a higher age is hidden.')}>
            <Select value={value.age} onChange={(e) => set({ ...value, age: e.target.value })} options={AGES.map((a) => ({ value: a, label: a }))} />
          </Row>
          <Row label={t('Allow titles with no rating')} desc={t('Off hides what has no rating, since nobody has said it is fit.')}>
            <Switch label={t('Allow titles with no rating')} checked={value.unrated} onChange={(unrated) => set({ ...value, unrated })} />
          </Row>
        </>
      )}
    </>
  )
}

type Time = { on: boolean; school: string; weekend: string; from: string; schoolNight: string; weekendUntil: string }
const timeOf = (rules: Limits['time']): Time => ({
  on: !!rules, school: String(rules?.schoolDayMinutes ?? 0), weekend: String(rules?.weekendMinutes ?? 0),
  from: rules?.from ?? '', schoolNight: rules?.schoolNightUntil ?? '', weekendUntil: rules?.weekendUntil ?? '',
})
const minutesOf = (text: string): number | undefined => {
  const n = Number(text.trim() || '0')
  return Number.isInteger(n) && n >= 0 && n <= 1440 ? n : undefined
}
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
]

// What a kids' or guest account may see: its age ratings, a separate one for music, which libraries, and which genres. What
// the person doesn't change goes back as it was, so a limit this page doesn't show isn't lost.
function LimitsDialog({ account, close }: Close & { account: Account }) {
  const { http } = useSession()
  const loaded = useReload(() => getLimits(http, account.id))
  const libraries = useReload(() => listLibraries(http))
  const name = account.displayName || account.name
  const ready = loaded.value && libraries.value
  return (
    <Dialog title={t('Limits for {name}', { name })} size="wide" className="set-modal" onClose={close} description={t('What {name} can see. Anything outside these limits doesn’t exist for them: not in lists, searches or counts.', { name })}>
      {loaded.failed ? <LoadFailed what={t('Limits')} why={why(loaded.failed)} retry={loaded.reload} />
        : libraries.failed && !libraries.value ? <LoadFailed what={t('Your libraries')} why={why(libraries.failed)} retry={libraries.reload} />
        : !ready ? <Spinner />
        : <LimitsForm account={account} base={loaded.value!} libraries={libraries.value!.libraries.map((l) => ({ id: l.id, name: l.name }))} close={close} />}
    </Dialog>
  )
}

function LimitsForm({ account, base, libraries, close }: Close & { account: Account; base: Limits; libraries: { id: string; name: string }[] }) {
  const { http } = useSession()
  const [ages, setAges] = useState(ageOf(base.ages, false))
  // Songs have almost no rating, so a limit for music lets them through unless told not to.
  const [music, setMusic] = useState(ageOf(base.kinds?.music, true))
  const [only, setOnly] = useState(base.libraryIds !== undefined)
  const [chosen, setChosen] = useState(new Set(base.libraryIds ?? []))
  const [onlyGenres, setOnlyGenres] = useState(!!base.onlyGenres?.length)
  const [onlyText, setOnlyText] = useState((base.onlyGenres ?? []).join('\n'))
  const [blockedOn, setBlockedOn] = useState(!!base.blockedGenres?.length)
  const [blockedText, setBlockedText] = useState((base.blockedGenres ?? []).join('\n'))
  const [kept, setKept] = useState(!!base.keptOnDevice)
  const [time, setTime] = useState(timeOf(base.time))
  const [off, setOff] = useState(new Set<LimitFeature>(base.off ?? []))
  const [channelsLimited, setChannelsLimited] = useState(!!base.channels)
  const [channels, setChannels] = useState(base.channels ?? { library: true, tuner: true })
  const f = useFormState<'onlyGenres' | 'blockedGenres' | 'libraryIds' | 'time'>()

  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (f.busy) return
    const wanted = linesOf(onlyText), never = linesOf(blockedText)
    const found: { onlyGenres?: string; blockedGenres?: string; time?: string } = {}
    const school = minutesOf(time.school), weekend = minutesOf(time.weekend)
    if (time.on && (school === undefined || weekend === undefined)) found.time = t('Minutes a day are a whole number from 0 to 1440.')
    if (onlyGenres && !wanted.length) found.onlyGenres = t('Type at least one genre, or turn this off.')
    else if (wanted.length > LIMITS.Limits.onlyGenres.maxItems) found.onlyGenres = tn('At most {count} genre.', 'At most {count} genres.', LIMITS.Limits.onlyGenres.maxItems)
    if (blockedOn && never.length > LIMITS.Limits.blockedGenres.maxItems) found.blockedGenres = tn('At most {count} genre.', 'At most {count} genres.', LIMITS.Limits.blockedGenres.maxItems)
    if (!f.check(found)) return
    // The whole object goes, as the server replaces the limits: start from what it said, change only what this form shows.
    const next: Limits = { ...base }
    const age = (a: Age) => ({ age: Number(a.age), unrated: a.unrated })
    if (ages.on) next.ages = age(ages); else delete next.ages
    const kinds = { ...next.kinds }
    if (music.on) kinds.music = age(music); else delete kinds.music
    if (Object.keys(kinds).length) next.kinds = kinds; else delete next.kinds
    // Libraries that no longer exist are dropped, and the order stays the server's.
    if (only) next.libraryIds = libraries.filter((l) => chosen.has(l.id)).map((l) => l.id); else delete next.libraryIds
    if (onlyGenres) next.onlyGenres = wanted; else delete next.onlyGenres
    if (blockedOn && never.length) next.blockedGenres = never; else delete next.blockedGenres
    if (kept) next.keptOnDevice = true; else delete next.keptOnDevice
    const rules = {
      ...(school ? { schoolDayMinutes: school } : {}), ...(weekend ? { weekendMinutes: weekend } : {}),
      ...(time.from ? { from: time.from } : {}), ...(time.schoolNight ? { schoolNightUntil: time.schoolNight } : {}),
      ...(time.weekendUntil ? { weekendUntil: time.weekendUntil } : {}),
    }
    if (time.on && Object.keys(rules).length) next.time = rules; else delete next.time
    if (off.size) next.off = FEATURES.map((x) => x.feature).filter((x) => off.has(x)); else delete next.off
    if (channelsLimited) next.channels = channels; else delete next.channels
    void f.send(['onlyGenres', 'blockedGenres', 'libraryIds', 'time'], async () => {
      await setLimits(http, account.id, next)
      close(); toast(t('Limits saved'))
    })
  }
  const toggle = (id: string, on: boolean) => setChosen((was) => { const now = new Set(was); if (on) now.add(id); else now.delete(id); return now })
  const group = (title: ReactNode, children: ReactNode) => <fieldset className="app-fieldset"><legend>{title}</legend>{children}</fieldset>

  return (
    <form ref={f.form} className="ui-dialog-form" noValidate onSubmit={submit}>
      {group(t('Age rating'), <>
        <AgeRows title={t('Limit by age rating')} desc={t('Hides titles rated for an older age.')} value={ages} set={setAges} />
        <AgeRows title={t('A separate limit for music')} desc={t('Most songs have no rating, so music can have a limit of its own.')} value={music} set={setMusic} />
      </>)}
      {group(t('Libraries'), <>
        <Row label={t('Only some libraries')} desc={t('Off, every library can be opened. On, only the ones ticked, and none if none is.')}>
          <Switch label={t('Only some libraries')} checked={only} onChange={setOnly} />
        </Row>
        {only && (libraries.length
          ? <div className="app-ticks" role="group" aria-label={t('Libraries this account may open')}>{libraries.map((l) => <Tick key={l.id} checked={chosen.has(l.id)} onChange={(on) => toggle(l.id, on)} title={l.name} />)}</div>
          : <p className="muted">{t('There are no libraries yet.')}</p>)}
      </>)}
      {group(t('Genres'), <>
        <Row label={t('Only these genres')} desc={t('Only titles with one of them can be seen.')}><Switch label={t('Only these genres')} checked={onlyGenres} onChange={setOnlyGenres} /></Row>
        {onlyGenres && <Field label={t('Genres to allow')} hint={t('One on each line.')} error={f.problems.onlyGenres}><Textarea rows={3} value={onlyText} onChange={(e) => setOnlyText(e.target.value)} spellCheck={false} /></Field>}
        <Row label={t('Never these genres')} desc={t('Titles with any of them are hidden.')}><Switch label={t('Never these genres')} checked={blockedOn} onChange={setBlockedOn} /></Row>
        {blockedOn && <Field label={t('Genres to hide')} hint={t('One on each line.')} error={f.problems.blockedGenres}><Textarea rows={3} value={blockedText} onChange={(e) => setBlockedText(e.target.value)} spellCheck={false} /></Field>}
      </>)}
      {group(t('Screen time'), <>
        <Row label={t('Limit screen time')} desc={t('How long it may play each day, and between which hours. Counted by the server, on every device.')}>
          <Switch label={t('Limit screen time')} checked={time.on} onChange={(on) => setTime({ ...time, on })} />
        </Row>
        {time.on && <>
          {f.problems.time && <div className="error" role="alert">{f.problems.time}</div>}
          <Field label={t('Minutes on a school day')} hint={t('Monday to Friday. 0 is no daily limit: only the hours apply.')}>
            <Input inputMode="numeric" value={time.school} onChange={(e) => setTime({ ...time, school: e.target.value })} />
          </Field>
          <Field label={t('Minutes at the weekend')} hint={t('Saturday and Sunday.')}>
            <Input inputMode="numeric" value={time.weekend} onChange={(e) => setTime({ ...time, weekend: e.target.value })} />
          </Field>
          <Field label={t('Not before')} hint={t('Left empty, the day starts at 6:00 when there is a bedtime.')}>
            <Input type="time" value={time.from} onChange={(e) => setTime({ ...time, from: e.target.value })} />
          </Field>
          <Field label={t('Bedtime before a school day')} hint={t('Sunday to Thursday evenings.')}>
            <Input type="time" value={time.schoolNight} onChange={(e) => setTime({ ...time, schoolNight: e.target.value })} />
          </Field>
          <Field label={t('Bedtime at the weekend')} hint={t('Friday and Saturday evenings.')}>
            <Input type="time" value={time.weekendUntil} onChange={(e) => setTime({ ...time, weekendUntil: e.target.value })} />
          </Field>
        </>}
      </>)}
      {group(t('What it can do'), <div className="app-ticks" role="group" aria-label={t('What this account can do')}>
        {FEATURES.map((x) => <Tick key={x.feature} checked={!off.has(x.feature)} title={x.title()} text={x.text()}
          onChange={(on) => setOff((was) => { const now = new Set(was); if (on) now.delete(x.feature); else now.add(x.feature); return now })} />)}
      </div>)}
      {group(t('Live TV'), <>
        <Row label={t('Only some channels')} desc={t('Off, every channel can be watched.')}>
          <Switch label={t('Only some channels')} checked={channelsLimited} onChange={setChannelsLimited} />
        </Row>
        {channelsLimited && <div className="app-ticks" role="group" aria-label={t('Channels this account may watch')}>
          <Tick checked={channels.library} onChange={(library) => setChannels({ ...channels, library })} title={t('The server’s own channels')} text={t('Made from its libraries.')} />
          <Tick checked={channels.tuner} onChange={(tuner) => setChannels({ ...channels, tuner })} title={t('Tuner and internet channels')} text={t('Broadcast and streamed TV.')} />
        </div>}
      </>)}
      {group(t('Devices'), <>
        <Row label={t('Kept on its devices')} desc={t('Signing out, or switching to another account, takes the parents’ PIN. Set the PIN in General.')}>
          <Switch label={t('Kept on its devices')} checked={kept} onChange={setKept} />
        </Row>
      </>)}
      {f.failure && <div className="error" role="alert">{f.failure}</div>}
      <Actions close={close} busy={f.busy} submit={t('Save')} />
    </form>
  )
}
