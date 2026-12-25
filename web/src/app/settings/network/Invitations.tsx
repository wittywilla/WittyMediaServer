// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Invitations of every kind: making one as a file, letting in the devices that wait, and taking them back.
import { useEffect, useRef, useState, type FormEvent } from 'react'
import { date, t, tn } from '../../../i18n'
import { Button } from '../../../ui/Button'
import { Field, Input, Select, Switch } from '../../../ui/Field'
import { ask, Dialog } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import {
  answerP2pInvitation, createP2pInvitationFile, endP2pInvitation, endP2pInvitations, listP2pInvitations, LIMITS,
  type P2pInvitation, type P2pInvitationDevice, type P2pInvitationFile, type P2pInvitationFileNew,
} from '../../api/client.generated'
import { Failed } from '../../api/http'
import { useFormState, useReload } from '../../forms'
import { useMe, useSession } from '../../session'
import { Row, Section, Spinner, Tick } from '../../ui/parts'
import { why } from '../../words'
import { fileNeedsWords, needsPassword, ownPasswordProblem } from './model'
import { CopyLine, OwnerDialog, saveBytes, type OwnerAsk } from './parts'
import './network.css'

const EVERY = 4000
const PAGE = 6
const time = (at: string) => date(at, { dateStyle: 'medium', timeStyle: 'short' })

/** The list, asked for again while the page is seen: a device may be waiting. */
export function useInvitations() {
  const { http } = useSession()
  const list = useReload(() => listP2pInvitations(http))
  const again = useRef(list.reload)
  again.current = list.reload
  useEffect(() => {
    const timer = window.setInterval(() => { if (!document.hidden) again.current() }, EVERY)
    return () => window.clearInterval(timer)
  }, [])
  return list
}
export type Invitations = ReturnType<typeof useInvitations>

/** Devices that wait for a yes. Nothing at all when there are none. */
export function Waiting({ list }: { list: Invitations }) {
  const waiting = (list.value?.invitations ?? []).flatMap((i) => i.waiting.map((d) => ({ i, d })))
  if (!waiting.length) return null
  return (
    <Section title={tn('A device wants to come in', '{count} devices want to come in', waiting.length)}
      desc={t('Ask whoever holds it for the six digits on its screen. The name proves nothing: anyone can choose it.')}>
      {waiting.some(({ i }) => i.uses === 1 && i.waiting.length > 1) && <div className="app-pad"><p className="inv-warn">{t('Two devices or more use an invitation meant for one. Let in only the one whose number you were told.')}</p></div>}
      {waiting.map(({ i, d }) => <WaitingDevice key={i.id + d.id} invitation={i} device={d} reload={list.reload} />)}
    </Section>
  )
}

function WaitingDevice({ invitation: i, device: d, reload }: { invitation: P2pInvitation; device: P2pInvitationDevice; reload: () => void }) {
  const { http } = useSession()
  const [number, setNumber] = useState('')
  const [busy, setBusy] = useState(false)
  const { form, problems, check } = useFormState<'number'>()
  const digits = number.replace(/\D/g, '')
  const letIn = async (e: FormEvent) => {
    e.preventDefault()
    if (busy || !check(digits.length === 6 ? {} : { number: t('Type the six digits the device shows.') })) return
    setBusy(true)
    try {
      await answerP2pInvitation(http, i.id, { device: d.id, number: digits })
      toast(t('{name} is let in', { name: d.name }))
      reload()
    } catch (err) {
      if (err instanceof Failed && err.code === 'invalid') check({ number: why(err) })
      else { toast(why(err), { tone: 'danger' }); reload() }
    } finally { setBusy(false) }
  }
  const turnAway = async () => {
    setBusy(true)
    try { await answerP2pInvitation(http, i.id, { device: d.id }); toast(t('Turned away')) } catch (err) { toast(why(err), { tone: 'danger' }) } finally { setBusy(false); reload() }
  }
  return (
    <form ref={form} className="app-pad inv-waiting" noValidate onSubmit={(e) => void letIn(e)}>
      <div>
        <b id={`inv-who-${d.id}`}><bdi>{d.name}</bdi></b>
        <small>{[t('Will be signed in as {name}', { name: i.user }), i.name, time(d.at)].filter(Boolean).join(' · ')}</small>
      </div>
      <div className="inv-answer">
        <Field label={t('Number on its screen')} error={problems.number}>
          <Input className="inv-number" value={number} onChange={(e) => setNumber(e.target.value)} inputMode="numeric" autoComplete="off" maxLength={8} dir="ltr" />
        </Field>
        <div className="inv-do">
          <Button type="submit" variant={digits.length === 6 ? 'primary' : undefined} busy={busy}>{t('Let it in')}</Button>
          <Button disabled={busy} onClick={() => void turnAway()} aria-describedby={`inv-who-${d.id}`}>{t('Turn away')}</Button>
        </div>
      </div>
    </form>
  )
}

const called = (i: P2pInvitation) => i.name || t('For {name}', { name: i.user })
// It ran out and let nobody in: there is nothing to take back.
const over = (i: P2pInvitation) => i.state === 'expired' && !i.devices.length
const wayWord = (i: P2pInvitation) => i.way === 'file' ? t('File') : i.way === 'tv' ? t('TV set up from a phone') : i.way === 'code' ? t('Code from a device') : t('QR code or link')

function stateLine(i: P2pInvitation) {
  if (i.state === 'open') return i.uses === 1 ? t('Works until {time}', { time: time(i.until) }) : t('{used} of {uses} used, works until {time}', { used: i.used, uses: i.uses, time: time(i.until) })
  const who = i.devices.map((d) => d.name).join(', ')
  if (i.state === 'used') return t('Used by {devices}', { devices: who })
  return who ? t('Ran out. Used by {devices}', { devices: who }) : t('Ran out, and nobody used it')
}

/** Every invitation that is kept, and taking them back. */
export function InvitationList({ list }: { list: Invitations }) {
  const { http } = useSession()
  const me = useMe()
  const [shown, setShown] = useState(PAGE)
  const [ending, setEnding] = useState<P2pInvitation | null>(null)
  if (list.failed && !list.value) return (
    <Section title={t('Invitations')}>
      <Row label={t('The list didn’t load. Your devices still work.')} desc={why(list.failed)}><Button size="sm" onClick={list.reload}>{t('Try again')}</Button></Row>
    </Section>
  )
  if (!list.value) return <Spinner />
  const all = list.value.invitations
  if (!all.length) return null
  const open = all.filter((i) => i.state === 'open').length
  const clear = async (i: P2pInvitation) => {
    try { await endP2pInvitation(http, i.id) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { list.reload() }
  }
  const everything = async () => {
    if (!await ask({
      title: tn('Take back the open invitation?', 'Take back all {count} open invitations?', open),
      body: t('Nobody new gets in with them. Devices that are in stay in.'), confirm: t('Take back'), danger: true,
    })) return
    try { await endP2pInvitations(http); toast(t('Taken back')) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { list.reload() }
  }
  return (
    <Section title={t('Invitations')} desc={t('Used ones stay here for 30 days, so you can take back what came in with them.')}
      actions={open > 1 && <Button size="sm" onClick={() => void everything()}>{t('Take back all open ones')}</Button>}>
      {all.slice(0, shown).map((i) => (
        <Row key={i.id} label={<bdi>{called(i)}</bdi>} desc={<>
          {[wayWord(i), i.name ? t('for {name}', { name: i.user }) : '', me.role === 'admin' && i.by ? t('made by {name}', { name: i.by }) : '', stateLine(i)].filter(Boolean).join(' · ')}
          {i.others > 0 && <span className="inv-warn">{t('Someone else tried it after it was used. If you don’t know the device that came in, take it back together with that device.')}</span>}
        </>}>
          <Button size="sm" onClick={() => over(i) ? void clear(i) : setEnding(i)} aria-label={(over(i) ? t('Clear {name}', { name: called(i) }) : t('Take back {name}', { name: called(i) }))}>{over(i) ? t('Clear') : t('Take back')}</Button>
        </Row>
      ))}
      {all.length > shown && <div className="app-pad"><Button size="sm" onClick={() => setShown(shown + PAGE)}>{t('Show more')}</Button></div>}
      {ending && <TakeBack invitation={ending} close={() => { setEnding(null); list.reload() }} />}
    </Section>
  )
}

function TakeBack({ invitation: i, close }: { invitation: P2pInvitation; close: () => void }) {
  const { http } = useSession()
  const [devices, setDevices] = useState(i.others > 0)
  const [busy, setBusy] = useState(false)
  const back = async () => {
    setBusy(true)
    try { await endP2pInvitation(http, i.id, { devices }); toast(t('Taken back')); close() } catch (e) { toast(why(e), { tone: 'danger' }); setBusy(false) }
  }
  return (
    <Dialog alert size="sm" title={t('Take this invitation back?')} onClose={close}
      description={i.state === 'open' ? t('Nobody gets in with it from now on.') : t('Nobody can use it any more. It leaves the list.')}
      actions={<><Button variant="ghost" autoFocus onClick={close}>{t('Cancel')}</Button><Button variant="danger" busy={busy} onClick={() => void back()}>{t('Take back')}</Button></>}>
      {i.devices.length > 0 && <Tick checked={devices} onChange={setDevices} title={tn('Also remove the device that came in', 'Also remove the {count} devices that came in', i.devices.length)} text={t('Cut off at once and signed out: {devices}', { devices: i.devices.map((d) => d.name).join(', ') })} />}
    </Dialog>
  )
}

const HOURS = [1, 24, 72, 168, 720]
const hoursWord = (h: number) => h < 24 ? tn('One hour', '{count} hours', h) : tn('One day', '{count} days', h / 24)

/** Makes a file, and hands it over with its password. */
export function FileDialog({ as: first, people, close }: { as: string; people: { value: string; label: string }[]; close: () => void }) {
  const { http } = useSession()
  const me = useMe()
  const [as, setAs] = useState(first)
  const boss = needsPassword(me.role, as)
  const asName = as ? people.find((p) => p.value === as)?.label ?? '' : me.displayName || me.name
  const [name, setName] = useState('')
  const [hours, setHours] = useState(24)
  const [uses, setUses] = useState(1)
  const [asks, setAsks] = useState(true)
  const [lock, setLock] = useState<'made' | 'own' | 'none'>('made')
  const [own, setOwn] = useState('')
  const [see, setSee] = useState(false)
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState('')
  const [owner, setOwner] = useState<OwnerAsk | null>(null)
  const [made, setMade] = useState<P2pInvitationFile | null>(null)
  const { form, problems, check } = useFormState<'own'>()
  const words = fileNeedsWords({ administrator: boss, hours, uses, asks })
  const chosen = words ? 'made' : lock

  if (made) return <HandOver file={made} own={chosen === 'own'} locked={chosen !== 'none'} close={close} />

  const make = async (password?: string, twoFactorCode?: string) => {
    const wish: P2pInvitationFileNew = { userId: as || undefined, password, twoFactorCode, name: name.trim() || undefined, hours, uses, asks, lock: chosen, filePassword: chosen === 'own' ? own : undefined }
    setMade(await createP2pInvitationFile(http, wish))
  }
  const submit = async (e: FormEvent) => {
    e.preventDefault()
    const wrong = chosen === 'own' ? ownPasswordProblem(own, [name, asName]) : ''
    if (busy || !check(wrong ? { own: wrong === 'short' ? t('Use at least 12 characters, or let the server make one.') : t('Choose something that isn’t a name.') } : {})) return
    setFailure('')
    if (boss) {
      setOwner({ title: t('Make an administrator?'), body: t('This makes someone an administrator. They could change everything on your server.'), action: t('Make the file'), run: make })
      return
    }
    setBusy(true)
    try { await make() } catch (err) {
      if (err instanceof Failed && err.field === '/filePassword') check({ own: why(err) })
      else setFailure(why(err))
      setBusy(false)
    }
  }
  return (
    <Dialog title={t('Make an invitation file')} onClose={close} description={t('Send it to someone, or put it on a USB stick. Their app opens it and connects to this server.')}>
      <form ref={form} className="ui-dialog-form" noValidate onSubmit={(e) => void submit(e)}>
        <Field label={t('Whoever opens it is signed in as')} hint={!as && !boss && uses > 1 ? t('Every one of these devices gets in as you, and sees what you see.') : undefined}>
          {people.length > 1 ? <Select value={as} onChange={(e) => setAs(e.target.value)} options={people} /> : <Input value={people[0]?.label ?? ''} readOnly />}
        </Field>
        <Field label={t('Name for this invitation')} hint={t('Only you see this, in the list of invitations.')}>
          <Input value={name} onChange={(e) => setName(e.target.value)} maxLength={LIMITS.P2pInvitationFileNew.name.maxLength} autoComplete="off" autoFocus />
        </Field>
        <div className="inv-two">
          <Field label={t('How long does it work?')}>
            <Select value={String(hours)} onChange={(e) => setHours(Number(e.target.value))} options={HOURS.map((h) => ({ value: String(h), label: hoursWord(h) }))} />
          </Field>
          {!boss && <Field label={t('For how many devices?')}>
            <Select value={String(uses)} onChange={(e) => setUses(Number(e.target.value))} options={[1, 2, 3, 5, 10, 20].map((n) => ({ value: String(n), label: tn('One device', '{count} devices', n) }))} />
          </Field>}
        </div>
        {!boss && <Tick checked={asks} onChange={setAsks} title={t('Ask me before letting a device in')} text={t('It shows six digits, and you type them here.')} />}
        <Field label={t('Password')} hint={words && !boss ? t('A file that lasts longer than a day, works more than once or doesn’t ask you first gets a password made here.') : boss ? t('A file for an administrator always gets a password made here, and always asks first.') : undefined}>
          <Select value={chosen} disabled={words} onChange={(e) => setLock(e.target.value as typeof lock)} options={[
            { value: 'made', label: t('Make a strong one for me') }, { value: 'own', label: t('My own') }, { value: 'none', label: t('No password') },
          ]} />
        </Field>
        {chosen === 'own' && <>
          <Field label={t('Your password for the file')} required error={problems.own} hint={t('At least 12 characters. Several words that don’t belong together are easiest to type.')}>
            <Input type={see ? 'text' : 'password'} value={own} onChange={(e) => setOwn(e.target.value)} maxLength={LIMITS.P2pInvitationFileNew.filePassword.maxLength} autoComplete="new-password" spellCheck={false} />
          </Field>
          <Tick checked={see} onChange={setSee} title={t('Show the password')} />
          <p className="inv-warn">{t('Choose one you don’t use anywhere else. Anyone with this file and its password can ask to join your server.')}</p>
        </>}
        {chosen === 'none' && <div className="inv-warn" role="status">
          <p>{t('Anyone who gets this file can use it until it runs out or is used. Only do this if you hand it over yourself.')}</p>
        </div>}
        {!boss && (hours > 24 || uses > 1) && <p className="muted" role="status">{tn('This file works for {long}, for one device. You can take it back any time under Away from home.', 'This file works for {long}, for up to {count} devices. You can take it back any time under Away from home.', uses, { long: hoursWord(hours) })}</p>}
        {failure && <div className="error" role="alert">{failure}</div>}
        <div className="actions app-actions">
          {chosen === 'none' ? <>
            <Button type="submit" busy={busy}>{t('Make it without a password')}</Button>
            <Button variant="primary" onClick={() => setLock('made')}>{t('Add a password')}</Button>
          </> : <>
            <Button variant="ghost" onClick={close}>{t('Cancel')}</Button>
            <Button type="submit" variant="primary" busy={busy}>{t('Make the file')}</Button>
          </>}
        </div>
      </form>
      {owner && <OwnerDialog ask={owner} close={() => setOwner(null)} />}
    </Dialog>
  )
}

function HandOver({ file, own, locked, close }: { file: P2pInvitationFile; own: boolean; locked: boolean; close: () => void }) {
  const [saved, setSaved] = useState(false)
  const save = () => { saveBytes(file.file, file.fileName); setSaved(true) }
  const leave = async () => {
    if (!saved && !await ask({ title: t('Close without saving the file?'), body: t('It can’t be shown again. You would have to make a new one.'), confirm: t('Close'), danger: true })) return
    close()
  }
  return (
    <Dialog title={t('The file is ready')} onClose={() => void leave()} actions={<>
      {saved && <Button onClick={save}>{t('Save it again')}</Button>}
      {saved ? <Button variant="primary" onClick={() => void leave()}>{t('Done')}</Button> : <Button variant="primary" autoFocus onClick={save}>{t('Save the file')}</Button>}
    </>}>
      <div className="away-code">
        <p><b dir="auto">{file.fileName}</b><br />{t('Works until {time}', { time: time(file.until) })}</p>
        {file.filePassword && <div className="inv-secret">
          <p>{t('Its password. It is shown only now:')}</p>
          <CopyLine value={file.filePassword} block copyWord={t('Copy the password')} />
        </div>}
        {locked && <p className="inv-warn">{t('Send the password another way than the file, for example by phone. Don’t put both in one message.')}</p>}
        {locked && <p className="muted">{own ? t('Forgot the password? It can’t be recovered. Take this file back and make a new one.') : t('Lost the password? It can’t be recovered. Take this file back and make a new one.')}</p>}
        {!locked && <p className="inv-warn">{t('It has no password: hand it over yourself, and take it back if it gets lost.')}</p>}
      </div>
    </Dialog>
  )
}

/** The administrator's two rules for files. */
export function FileRules({ files, asks, busy, save }: { files: boolean; asks: boolean; busy: boolean; save: (c: { inviteFiles?: boolean; inviteAsks?: boolean }) => void }) {
  return (
    <Section title={t('Invitation files')}>
      <Row label={t('People can make invitation files')} desc={t('Every adult, for themselves and for the kids and guests they look after.')}>
        <Switch label={t('People can make invitation files')} checked={files} disabled={busy} onChange={(v) => save({ inviteFiles: v })} />
      </Row>
      {files && <Row label={t('An administrator lets in every device')} desc={t('Off, whoever made the file does, or nobody when they choose so.')}>
        <Switch label={t('An administrator lets in every device')} checked={asks} disabled={busy} onChange={(v) => save({ inviteAsks: v })} />
      </Row>}
    </Section>
  )
}
