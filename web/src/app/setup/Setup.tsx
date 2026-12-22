// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useCallback, useRef, useState, type FormEvent, type ReactNode } from 'react'
import { t, tk, tn, tx } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input } from '../../ui/Field'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { addLibraryFolders, changeSettings, createFirstAccount, deleteLibrary, finishFirstRun, LIMITS, listLibraries, type Library } from '../api/client.generated'
import { Failed } from '../api/http'
import { deviceName } from '../device'
import { focusInvalid, useReload, wrongField } from '../forms'
import { LanguageSelect } from '../settings/Language'
import { Folders, LibraryForm, NotScanned } from '../libraries'
import { kindName } from '../roles'
import { useSession } from '../session'
import { Restarting } from '../settings/Restarting'
import { RESTORE_PATIENCE_MS, RestoreFlow, restoreLate } from '../settings/Restore'
import { useHeadingFocus, useTitle } from '../ui/a11y'
import { Bar, Brand, BrandMark, LoadFailed, Spinner, Tick } from '../ui/parts'
import { why } from '../words'
import { keepStep, setupLeft, type Later } from './left'
import { MusicStep } from './Music'
import { NetworkStep, PeopleStep, ReadyStep } from './more'

// First-time setup, in the old app's layout (oobe): welcome, the first account, the libraries, the people, music, the home network
// and what was made. It carries on after the account exists: from then on the person is signed in, and what they add is
// theirs to remove again. Where they were is kept in this browser, so loading the page again carries on from there.

type Step = 'welcome' | 'account' | Later
const STEPS: { id: Step; label: string }[] = [
  { id: 'welcome', label: tk('Welcome') },
  { id: 'account', label: tk('Account') },
  { id: 'libraries', label: tk('Libraries') },
  { id: 'people', label: tk('People') },
  { id: 'music', label: tk('Music') },
  { id: 'network', label: tk('Network') },
  { id: 'ready', label: tk('Ready') },
]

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

function Welcome({ next, restore }: { next: () => void; restore: () => void }) {
  return (
    <section className="oobe-welcome">
      <img className="oobe-welcome-logo" src="/icon.svg" alt="" />
      <StepHead title={t('Let’s set up your server')} lead={t('It takes a few minutes, and you can change everything later.')} />
      <div className="app-start-lang"><LanguageSelect /></div>
      <div className="app-start"><Button variant="primary" size="big" onClick={next}>{t('Get started')}</Button></div>
      <div className="app-start"><Button variant="ghost" onClick={restore}>{t('Restore a backup')}</Button></div>
    </section>
  )
}

// Instead of an account of its own, the server gets back what a backup holds: its accounts, libraries and settings.
function Restore({ back }: { back: () => void }) {
  const [waiting, setWaiting] = useState(false)
  const started = useCallback(() => setWaiting(true), [])
  if (waiting) return <Restarting title={t('Restore a backup')} words={t('The server is restarting to bring your data in. This can take a minute.')} late={restoreLate()} patience={RESTORE_PATIENCE_MS} />
  return (
    <section className="su-narrow">
      <StepHead title={t('Restore a backup')} lead={t('Every file is checked before anything changes. Afterwards you sign in with an account from the backup.')} />
      <RestoreFlow firstRun started={started} />
      <StepActions back={back}>{null}</StepActions>
    </section>
  )
}

type Problems = { name?: string; password?: string; again?: string; code?: string }

// Everything is checked when Create account is pressed, with the reason beside the field, rather than by a button that is
// off: a remote can't land on a button that's off, and it says nothing about why.
function Account({ back, next }: { back: () => void; next: () => void }) {
  const { http, keep, refresh } = useSession()
  const [name, setName] = useState('')
  const [password, setPassword] = useState('')
  const [again, setAgain] = useState('')
  const [show, setShow] = useState(false)
  const [serverName, setServerName] = useState('')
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
        <Field label={t('Password')} required error={problems.password}>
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
              <p>{t('The server prints the code in its own window when it starts. If it runs without a window, look at what it wrote when it started: the log, or in Docker, its output.')}</p>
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

function Libraries({ next }: { next: () => void }) {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => listLibraries(http))
  const [adding, setAdding] = useState(false)
  const libraries = value?.libraries

  const remove = async (library: Library) => {
    if (!await ask({ title: t('Remove {name}?', { name: library.name }), body: t('Its files stay where they are.'), confirm: t('Remove'), danger: true })) return
    try { await deleteLibrary(http, library.id); reload() } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  return (
    <section className="su-narrow">
      <StepHead title={t('Add your libraries')} lead={t('A library is a name and the folders it comes from. You can skip this and add them later in Settings.')} />
      <NotScanned />
      {failed ? <LoadFailed what={t('Your libraries')} why={why(failed)} retry={reload} />
        : !libraries ? <Spinner />
        : (
          <>
            {libraries.length > 0 && (
              <ul className="app-setup-libs" aria-label={t('Libraries')}>
                {libraries.map((l) => (
                  <li key={l.id}>
                    <div><b>{l.name}</b> <span className="muted">{kindName(l.kind)}</span><Folders library={l} /></div>
                    <Button size="sm" onClick={() => void remove(l)} aria-label={t('Remove {name}', { name: l.name })}>{t('Remove')}</Button>
                  </li>
                ))}
              </ul>
            )}
            {adding || libraries.length === 0
              ? <LibraryForm onCancel={libraries.length ? () => setAdding(false) : undefined} onSave={async (input) => { await addLibraryFolders(http, input); setAdding(false); reload() }} />
              : <Button onClick={() => setAdding(true)}>{t('Add a library')}</Button>}
          </>
        )}
      <StepActions>
        <Button variant={libraries?.length ? 'primary' : 'ghost'} size="big" onClick={next}>{libraries?.length ? t('Continue') : t('Skip for now')}</Button>
      </StepActions>
    </section>
  )
}

export default function Setup({ onFinish }: { onFinish: (to?: string) => void }) {
  const { server, http } = useSession()
  const [step, show] = useState<Step>(() => (server.setupRequired ? 'welcome' : setupLeft() ?? 'welcome'))
  const setStep = (to: Step) => { if (to !== 'welcome' && to !== 'account') keepStep(to); show(to); window.scrollTo({ top: 0 }) }
  // Until the server is told, only administrators can sign in and no device can be connected, so it is told first.
  const finish = async (to?: string) => {
    try { await finishFirstRun(http) } catch (e) { toast(why(e), { tone: 'danger' }); return }
    keepStep(null)
    onFinish(to)
  }
  const at = STEPS.findIndex((s) => s.id === step)
  const [restoring, setRestoring] = useState(false)
  useHeadingFocus(restoring ? 'restore' : step)
  return (
    <div className="oobe">
      <div className="oobe-glow" aria-hidden="true" />
      <div className="oobe-shell">
        <header className="oobe-head">
          <div className="brand"><BrandMark server={server} /><Brand server={server} /></div>
          <div className="su-progress">
            <div className="su-progress-line">
              <p className="su-progress-words" id="su-where">{t('Step {at} of {of}', { at: at + 1, of: STEPS.length })}<span className="su-where-name"> · {tx(STEPS[at].label)}</span></p>
            </div>
            <a className="help-inline" href="/help/getting-started" target="_blank" rel="noopener">{t('Getting started guide')}<span className="sr-only"> {t('(opens in a new tab)')}</span></a>
            <Bar value={((at + 1) / STEPS.length) * 100} label={t('How far through setup')} />
          </div>
        </header>
        <div className="oobe-body">
          <nav className="oobe-steps" aria-label={t('Setup steps')}>
            <ol>
              {STEPS.map((s, i) => {
                const state = i < at ? 'done' : i === at ? 'now' : 'todo'
                // Back to a step that was done: not the first two, whose account exists now.
                const again = i > 1 && i < at
                return (
                  <li key={s.id} className={'oobe-step ' + state} aria-current={state === 'now' ? 'step' : undefined}>
                    {again
                      ? <button type="button" onClick={() => setStep(s.id)}><i aria-hidden="true">✓</i><span className="oobe-step-label">{tx(s.label)}</span><span className="sr-only"> {t('(done)')}</span></button>
                      : <span><i aria-hidden="true">{state === 'done' ? '✓' : i + 1}</i><span className="oobe-step-label">{tx(s.label)}</span>{state === 'done' && <span className="sr-only"> {t('(done)')}</span>}</span>}
                  </li>
                )
              })}
            </ol>
          </nav>
          <div className="oobe-col">
            <main id="main" tabIndex={-1} className="oobe-card su-card-main" key={restoring ? 'restore' : step} aria-describedby="su-where">
              {step === 'welcome' && (restoring ? <Restore back={() => setRestoring(false)} /> : <Welcome next={() => setStep('account')} restore={() => setRestoring(true)} />)}
              {step === 'account' && <Account back={() => setStep('welcome')} next={() => setStep('libraries')} />}
              {step === 'libraries' && <Libraries next={() => setStep('people')} />}
              {step === 'people' && (
                <PeopleStep head={<StepHead title={t('Who will use it?')} lead={t('Give everyone their own account, so what they watch and what they may see is theirs. You can add people later in Settings.')} />}
                  actions={<StepActions back={() => setStep('libraries')}><Button variant="primary" size="big" onClick={() => setStep('music')}>{t('Continue')}</Button></StepActions>} />
              )}
              {step === 'music' && (
                <MusicStep head={<StepHead title={t('Lyrics and karaoke')} lead={t('Lyrics beside your songs work already. These find the rest online.')} />}
                  actions={<StepActions back={() => setStep('people')}><Button variant="primary" size="big" onClick={() => setStep('network')}>{t('Continue')}</Button></StepActions>} />
              )}
              {step === 'network' && (
                <NetworkStep head={<StepHead title={t('Your home network')} lead={t('How the other devices at home reach this server. It works as it is; change the port only if something else uses it.')} />}
                  actions={<StepActions back={() => setStep('music')}><Button variant="primary" size="big" onClick={() => setStep('ready')}>{t('Continue')}</Button></StepActions>} />
              )}
              {step === 'ready' && (
                <ReadyStep head={<StepHead title={t('You’re all set')} />}
                  actions={<StepActions back={() => setStep('network')}><Button size="big" onClick={() => void finish('/away')}>{t('Connect a device')}</Button><Button variant="primary" size="big" onClick={() => void finish()}>{t('Finish')}</Button></StepActions>} />
              )}
            </main>
          </div>
        </div>
      </div>
    </div>
  )
}
