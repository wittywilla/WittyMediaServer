// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useRef, useState, type FormEvent, type ReactNode, lazy, Suspense } from 'react'
import { t, tn } from '../../i18n'
import { IconDevices, IconPlug, IconUsers } from '../../icons'
import { Button } from '../../ui/Button'
import { Field, Input } from '../../ui/Field'
import { toast } from '../../ui/Toast'
import { changeSettings, createFirstAccount, finishFirstRun, getDataLocation, getFirstRun, getUpgrade, LIMITS, listModuleSteps, saveFirstRun, type ModuleStep } from '../api/client.generated'
import { Failed } from '../api/http'
import { deviceName } from '../device'
import { focusInvalid, useReload, wrongField } from '../forms'
import FirstLanguage from '../language/First'
import { LanguageGlobe } from '../language/corner'
import { useSession } from '../session'
import { useHeadingFocus, useTitle } from '../ui/a11y'
import { Bar, Brand, BrandMark, Spinner, Tick } from '../ui/parts'
import { why } from '../words'
import { keepAdvanced, keepStep, leftAdvanced, setupLeft } from './left'
import { LogosStep, DetailsStep } from './Details'
import { Asking, FromOld } from './FromOld'
import { ListingsStep } from './Listings'
import { LookStep } from './Look'
import { MediaStep } from './Media'
import { ModulesStep, ModuleStepPage } from './ModulesStep'
import { BringStep, NameStep, NetworkStep, PeopleStep, ReadyStep, RemoteStep, TwoStepStep } from './more'
import { MusicStep } from './Music'
import { RestoreStep } from './Restore'
import { LocaleStep } from './Locale'
import { StorageStep } from './Storage'
import { beforeAccount, currentStep, doneBefore, plan, type Step } from './steps.ts'
import './setup.css'

// First-time setup: welcome, the first account, then everything that can be chosen. It carries on after the account
// exists: from then on the person is signed in, and what they add is theirs to remove again. Where they were is kept in
// this browser, so loading the page again carries on from there. Every step after the account can be passed by.

const label = (s: Step): string => {
  switch (s.id) {
    case 'welcome': return t('Welcome')
    case 'locale': return t('Language and time')
    case 'account': return t('Account')
    case 'storage': return t('Data folder')
    case 'name': return t('Server name')
    case 'people': return t('People')
    case 'modules': return t('Modules')
    case 'media': return t('Media')
    case 'bring': return t('Bring your things over')
    case 'details': return t('Posters and details')
    case 'logos': return t('Logos')
    case 'music': return t('Lyrics and karaoke')
    case 'listings': return t('Where to watch')
    case 'look': return t('Look')
    case 'network': return t('Network')
    case 'remote': return t('Away from home')
    case 'twostep': return t('Two-step sign-in')
    case 'ready': return t('Ready')
    default: return s.label
  }
}

function StepHead({ title, lead }: { title: string; lead?: ReactNode }) {
  useTitle(title)
  return <><h1>{title}</h1>{lead && <p className="lead">{lead}</p>}</>
}

// The row at the foot of a step: Back on the left, what happens next on the right.
function StepActions({ back, children }: { back?: () => void; children: ReactNode }) {
  return (
    <div className="oobe-actions su-actions">
      {back ? <Button variant="ghost" onClick={back}>{t('Back')}</Button> : <span />}
      <span className="su-actions-go">{children}</span>
    </div>
  )
}

function Welcome({ start }: { start: (advanced: boolean) => void }) {
  const [restoring, setRestoring] = useState(false)
  useHeadingFocus('welcome', true)
  return (
    <section className="oobe-welcome">
      <img className="oobe-welcome-logo" src="/icon.svg" alt="" />
      <StepHead title={t('Let’s set up your server')} lead={t('It takes a few minutes, and you can change everything later.')} />
      <ul className="su-does">
        <li><IconDevices />{t('Plays your movies, shows, music and photos on your phone, computer and TV.')}</li>
        <li><IconUsers />{t('Keeps what each person watches and may see to themselves.')}</li>
        <li><IconPlug />{t('Adds more, such as live TV, games and discs, as modules.')}</li>
      </ul>
      <div className="app-start">
        <Button variant="primary" size="big" onClick={() => start(false)}>{t('Get started')}</Button>
        <Button size="big" onClick={() => start(true)}>{t('Advanced setup')}</Button>
      </div>
      <p><Button variant="ghost" aria-expanded={restoring} onClick={() => setRestoring((r) => !r)}>{restoring ? t('Close restore') : t('Restore from a backup')}</Button></p>
      {restoring && <RestoreStep />}
    </section>
  )
}

// A new language draws the whole app again. What setup must not forget meanwhile: that the language was asked, which
// step was open before there was an account to keep it under, and the names typed there (never the password).
const MediaLanguage = lazy(() => import('./MediaLanguage'))
const held = { asked: false, step: '', name: '', serverName: '', fresh: false }

type Problems = { name?: string; password?: string; again?: string; code?: string }

// Everything is checked when Create account is pressed, with the reason beside the field, rather than by a button that is
// off: a remote can't land on a button that's off, and it says nothing about why.
function Account({ back, next }: { back: () => void; next: () => void }) {
  const { http, keep, refresh } = useSession()
  const [name, setName] = useState(held.name)
  const [password, setPassword] = useState('')
  const [again, setAgain] = useState('')
  const [show, setShow] = useState(false)
  const [serverName, setServerName] = useState(held.serverName)
  useEffect(() => { held.name = name; held.serverName = serverName }, [name, serverName])
  // The server asks for it only of someone setting up from another computer, and says so when it is left out.
  const [needCode, setNeedCode] = useState(false)
  const [code, setCode] = useState('')
  const [problems, setProblems] = useState<Problems>({})
  const [failure, setFailure] = useState('')
  const [busy, setBusy] = useState(false)
  const form = useRef<HTMLFormElement>(null)
  const min = LIMITS.FirstAccount.password.minLength

  const submit = async (e: FormEvent) => {
    e.preventDefault()
    if (busy) return
    setFailure('')
    const found: Problems = {}
    if (!name.trim()) found.name = t('Type a name to sign in with.')
    if (password.length < min) found.password = tn('Your password needs at least {count} character.', 'Your password needs at least {count} characters.', min)
    else if (password !== again) found.again = t('The two passwords are different. Type it again.')
    if (needCode && !code.trim()) found.code = t('Type the setup code. Where to find it is just below.')
    setProblems(found)
    if (Object.keys(found).length) { focusInvalid(form.current); return }
    setBusy(true)
    try {
      const made = await createFirstAccount(http, {
        name: name.trim(), password, device: deviceName(navigator.userAgent, LIMITS.FirstAccount.device.maxLength),
        ...(needCode ? { setupCode: code.trim() } : {}),
      })
      // The account exists now, and nothing else may hold the password.
      setPassword(''); setAgain('')
      await keep(made)
      // The server's name is a nicety: if it can't be saved, setup goes on, and Settings has it.
      if (serverName.trim()) {
        try { await changeSettings(http, { serverName: serverName.trim() }); await refresh() } catch { toast(t('The server’s name couldn’t be saved. You can set it in Settings.'), { tone: 'danger' }) }
      }
      next()
    } catch (e) {
      if (e instanceof Failed && e.code === 'setup_code') {
        // The first time it asks for the code; with one typed, the code was wrong.
        setProblems({ code: needCode ? t('That setup code isn’t right. Check it and type it again.') : t('Type the setup code. Where to find it is just below.') })
        setNeedCode(true)
      } else {
        const field = wrongField(e)
        if (field === 'name' || field === 'password') setProblems({ [field]: why(e) }); else setFailure(why(e))
      }
      focusInvalid(form.current)
      setBusy(false)
    }
  }

  const type = show ? 'text' : 'password'
  return (
    <form ref={form} onSubmit={submit} noValidate className="su-narrow">
      <StepHead title={t('Create your account')} lead={t('You’ll use it to sign in and look after the server.')} />
      <div className="oobe-form su-form">
        <Field label={t('Name to sign in with')} required error={problems.name}>
          <Input value={name} onChange={(e) => setName(e.target.value)} maxLength={LIMITS.FirstAccount.name.maxLength} autoComplete="username" autoCapitalize="off" spellCheck={false} />
        </Field>
        <Field label={t('Password')} required error={problems.password} hint={problems.password ? undefined : tn('At least {count} character.', 'At least {count} characters.', min)}>
          <Input type={type} value={password} onChange={(e) => setPassword(e.target.value)} maxLength={LIMITS.FirstAccount.password.maxLength} autoComplete="new-password" />
        </Field>
        <Field label={t('Type it again')} required error={problems.again}>
          <Input type={type} value={again} onChange={(e) => setAgain(e.target.value)} maxLength={LIMITS.FirstAccount.password.maxLength} autoComplete="new-password" />
        </Field>
        <Tick checked={show} onChange={setShow} title={t('Show what I’m typing')} />
        <Field label={t('Server name')} hint={t('Optional. It is what everyone sees at the top of every page.')}>
          <Input value={serverName} onChange={(e) => setServerName(e.target.value)} maxLength={LIMITS.SettingsChange.serverName.maxLength} autoComplete="off" />
        </Field>
        {needCode && (
          <>
            <Field label={t('Setup code')} required error={problems.code}>
              <Input className="mono" value={code} onChange={(e) => setCode(e.target.value)} maxLength={LIMITS.FirstAccount.setupCode.maxLength} autoComplete="off" autoCapitalize="characters" spellCheck={false} />
            </Field>
            <div className="su-where">
              <p>{t('You’re on a different device from the server, so it asks for a code to prove the server is yours.')}</p>
              <p>{t('On the server’s computer, open setup-code.txt in the server’s data folder. In Docker: docker logs wittymediaserver')}</p>
            </div>
          </>
        )}
      </div>
      {failure && <div className="error su-gap" role="alert">{failure}</div>}
      <StepActions back={back}>
        <Button type="submit" variant="primary" size="big" busy={busy}>{busy ? t('Creating…') : t('Create account')}</Button>
      </StepActions>
    </form>
  )
}

export default function Setup({ onFinish }: { onFinish: (to?: string) => void }) {
  const { http, server, me } = useSession()
  const signedIn = !!me
  const [advanced, setAdvanced] = useState(leftAdvanced)
  const [wanted, show] = useState(() => (server.setupRequired ? held.step || 'welcome' : setupLeft() ?? 'welcome'))
  const [asked, setAsked] = useState(held.asked)
  useEffect(() => { held.step = wanted }, [wanted])
  // An earlier server's data here is offered before anything else, until it is brought over or left.
  const [fresh, setFresh] = useState(held.fresh)
  const [bringing, setBringing] = useState(false)
  const old = useReload(async () => (server.setupRequired && !signedIn ? (await getUpgrade(http)).found : false))
  useEffect(() => { if (old.value) setBringing(true) }, [old.value])
  // Another browser, or one that forgot, carries on from the stage the server kept.
  useEffect(() => {
    if (!signedIn || setupLeft()) return
    let live = true
    getFirstRun(http).then((run) => {
      if (!live || run.complete) return
      const stage = ({ modules: 'modules', media: 'media', look: 'look', ready: 'ready' } as Record<string, string>)[run.step]
      if (stage) show(stage)
    }, () => {})
    return () => { live = false }
  }, [http, signedIn])
  // What the steps depend on, which can only be asked with an account. A question the server can't answer adds no step.
  const facts = useReload(async (): Promise<{ askData: boolean; moduleSteps: ModuleStep[] }> => {
    if (!signedIn) return { askData: false, moduleSteps: [] }
    const [data, steps] = await Promise.all([getDataLocation(http).catch(() => undefined), listModuleSteps(http).catch(() => undefined)])
    return { askData: !!data?.ask, moduleSteps: steps?.steps ?? [] }
  })
  useEffect(facts.reload, [signedIn]) // eslint-disable-line react-hooks/exhaustive-deps
  const steps = plan({ advanced, askData: facts.value?.askData ?? false, moduleSteps: facts.value?.moduleSteps ?? [] })
  const step = currentStep(steps, wanted, signedIn)
  const at = steps.findIndex((s) => s.id === step.id)
  useHeadingFocus(step.id)
  // Kept from the moment there is an account, so a page loaded again carries on with setup.
  useEffect(() => { if (signedIn && !beforeAccount(step.id)) keepStep(step.id) }, [signedIn, step.id])

  const go = (to: Step) => {
    show(to.id)
    window.scrollTo({ top: 0 })
    if (beforeAccount(to.id)) return
    // The server keeps the stage too; setup goes on whether or not it could.
    if (signedIn) saveFirstRun(http, { step: to.stage, done: doneBefore(to.stage) }).catch(() => {})
  }
  const next = () => go(steps[at + 1])
  // Until the server knows setup is finished, only administrators can sign in: a failed save keeps the person here to
  // try again, and setup still carries on from this step next time.
  const finish = async (to?: string) => {
    try { await finishFirstRun(http) } catch (e) { toast(t('Setup couldn’t be marked as finished. {why}', { why: why(e) }), { tone: 'danger' }); return }
    keepStep(null)
    Object.assign(held, { asked: false, step: '', name: '', serverName: '', fresh: false })
    onFinish(to)
  }
  const start = (all: boolean) => { setAdvanced(all); keepAdvanced(all); show(all ? 'locale' : 'account') }
  // Back to a step that was done: never to the welcome or the account, which are over once there is an account.
  const before = at > 0 && beforeAccount(steps[at - 1].id) === beforeAccount(step.id) ? steps[at - 1] : undefined
  const row = (buttons: ReactNode) => <StepActions back={before && (() => go(before))}>{buttons}</StepActions>
  const actions = row(<Button variant="primary" size="big" onClick={next}>{t('Continue')}</Button>)
  const head = (title: string, lead?: ReactNode) => <StepHead title={title} lead={lead} />
  const page = () => {
    if (step.module) return <ModuleStepPage key={step.id} module={step.module.module} step={step.module.step} label={step.label} run={facts.value?.moduleSteps.find((m) => m.module === step.module!.module && m.step === step.module!.step)?.run}
      open={(to) => void finish(to)} back={before && (() => go(before))} next={next} />
    switch (step.id) {
      case 'welcome': return <Welcome start={start} />
      case 'locale': return <LocaleStep head={head(t('Language and time'))} actions={<StepActions back={() => show('welcome')}><Button variant="primary" size="big" onClick={() => show('account')}>{t('Continue')}</Button></StepActions>} />
      case 'account': return <Account back={() => show(advanced ? 'locale' : 'welcome')} next={() => show('after-account')} />
      case 'storage': return <StorageStep head={head(t('Where your data is kept'), t('Your libraries’ details, accounts, settings and artwork. Your media stays where it is.'))} actions={actions} />
      case 'name': return <NameStep head={head(t('Name your server'), t('Everyone sees it at the top of every page, in every app.'))} actions={actions} />
      case 'people': return <PeopleStep advanced={advanced} head={head(t('Who will use it?'), t('Give everyone their own account, so what they watch and what they may see is theirs. You can add people later in Settings.'))} actions={actions} />
      case 'modules': return <ModulesStep advanced={advanced} head={head(t('Add modules'), t('Each one adds something. You can add and remove them later in Settings.'))} row={row} next={next} changed={facts.reload} />
      case 'media': return <MediaStep head={<>{head(t('Add your media'), t('A library is a name and the folders it comes from. You can skip this and add them later in Settings.'))}<div className="su-narrow"><Suspense fallback={null}><MediaLanguage /></Suspense></div></>} row={row} next={next} />
      case 'bring': return <BringStep head={head(t('Bring your things over'), t('Coming from another media server? Bring what people watched, where they were, their ratings and their lists. If not, press Continue. It is in Settings later too.'))} actions={actions} />
      case 'details': return <DetailsStep head={head(t('Posters and details'), t('Where the server looks up what your files are.'))} actions={actions} />
      case 'logos': return <LogosStep head={head(t('Logos'))} actions={actions} />
      case 'music': return <MusicStep head={head(t('Lyrics and karaoke'), t('Lyrics beside your songs work already. These find the rest online.'))} actions={actions} />
      case 'listings': return <ListingsStep head={head(t('Where to watch'), t('See which of your own titles a streaming service lists. Off unless you turn it on, and nothing plays from those services.'))} actions={actions} />
      case 'look': return <LookStep head={head(t('Choose a look'), t('This is what everyone gets until they choose for themselves.'))} actions={actions} />
      case 'network': return <NetworkStep head={head(t('Your home network'), t('How the other devices at home reach this server. It works as it is; change the port only if something else uses it.'))} actions={actions} />
      case 'remote': return <RemoteStep head={head(t('Away from home'))} actions={actions} />
      case 'twostep': return <TwoStepStep head={head(t('Two-step sign-in'), t('A code from your phone as well as your password. Keep the recovery codes somewhere safe.'))} actions={actions} />
      default: return <ReadyStep head={head(t('You’re all set'))} actions={<StepActions back={before && (() => go(before))}><Button size="big" onClick={() => void finish('/away')}>{t('Connect a device')}</Button><Button variant="primary" size="big" onClick={() => void finish()}>{t('Finish')}</Button></StepActions>} />
    }
  }
  // Setup loads the facts before it shows a step after the account, so none appears out of order.
  const waiting = signedIn && !facts.value
  // Before any other word, the language.
  if (server.setupRequired && !signedIn && !asked && wanted === 'welcome') return <FirstLanguage done={() => { held.asked = true; setAsked(true) }} />
  // Until the person leaves it, this stands in for the steps: also after the server has an account.
  if (!fresh && (bringing || (!signedIn && old.value !== false))) {
    return (
      <div className="oobe">
        <div className="oobe-glow" aria-hidden="true" />
        <LanguageGlobe />
        <div className="oobe-shell">
          <header className="oobe-head"><div className="brand"><BrandMark server={server} /><Brand server={server} /></div></header>
          <main id="main" tabIndex={-1} className="oobe-card su-card-main su-from-old">
            {bringing
              ? <FromOld fresh={() => { held.fresh = true; setFresh(true) }} done={() => { setBringing(false); setFresh(true); held.fresh = true; show('after-account') }} />
              : <Asking failed={old.failed} retry={old.reload} />}
          </main>
        </div>
      </div>
    )
  }
  return (
    <div className="oobe">
      <div className="oobe-glow" aria-hidden="true" />
      <LanguageGlobe />
      <div className="oobe-shell">
        <header className="oobe-head">
          <div className="brand"><BrandMark server={server} /><Brand server={server} /></div>
          <div className="su-progress">
            <div className="su-progress-line">
              <p className="su-progress-words" id="su-where">{t('Step {at} of {of}', { at: at + 1, of: steps.length })}<span className="su-where-name"> · {label(step)}</span></p>
              <a className="help-inline" href="/help/getting-started" target="_blank" rel="noopener">{t('Getting started guide')}<span className="sr-only"> {t('(opens in a new tab)')}</span></a>
            </div>
            <Bar value={((at + 1) / steps.length) * 100} label={t('How far through setup')} />
          </div>
        </header>
        <div className="oobe-body">
          <nav className="oobe-steps" aria-label={t('Setup steps')}>
            <ol>
              {steps.map((s, i) => {
                const state = i < at ? 'done' : i === at ? 'now' : 'todo'
                const again = i < at && !beforeAccount(s.id)
                return (
                  <li key={s.id} className={'oobe-step ' + state} aria-current={state === 'now' ? 'step' : undefined}>
                    {again
                      ? <button type="button" onClick={() => go(s)}><i aria-hidden="true">✓</i><span className="oobe-step-label">{label(s)}</span><span className="sr-only"> {t('(done)')}</span></button>
                      : <span><i aria-hidden="true">{state === 'done' ? '✓' : i + 1}</i><span className="oobe-step-label">{label(s)}</span>{state === 'done' && <span className="sr-only"> {t('(done)')}</span>}</span>}
                  </li>
                )
              })}
            </ol>
          </nav>
          <div className="oobe-col">
            <main id="main" tabIndex={-1} className="oobe-card su-card-main" key={step.id} aria-describedby="su-where">
              {waiting ? <Spinner /> : page()}
            </main>
          </div>
        </div>
      </div>
    </div>
  )
}
