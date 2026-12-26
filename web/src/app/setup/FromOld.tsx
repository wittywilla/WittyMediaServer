// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useRef, useState, type FormEvent, type ReactNode } from 'react'
import { t, tn } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input, Select } from '../../ui/Field'
import { createSession, getUpgrade, LIMITS, startUpgrade, type Upgrade, type UpgradeOld, type UpgradeReport } from '../api/client.generated'
import { Failed } from '../api/http'
import { deviceName } from '../device'
import { focusInvalid } from '../forms'
import { useWhile } from '../restart'
import { useSession } from '../session'
import { useHeadingFocus, useTitle } from '../ui/a11y'
import { Bar, Spinner, Tick } from '../ui/parts'
import { why } from '../words'

// Bringing an earlier server's data over, in place of setting up from nothing. The server tells nothing about that data
// without the setup code. Nothing here changes the old files.

// Kept while the page is open, so that a change of language loses nothing.
const held = { code: '', downloaded: false }

function Head({ title, lead }: { title: string; lead?: ReactNode }) {
  useTitle(title)
  useHeadingFocus(title)
  return <><h1>{title}</h1>{lead && <p className="lead">{lead}</p>}</>
}

/** `done` is called once the person is signed in to the server the import made. */
export function FromOld({ fresh, done }: { fresh: () => void; done: () => void }) {
  const { http, keep } = useSession()
  const [code, setCode] = useState(held.code)
  const [view, setView] = useState<Upgrade | null>(null)
  const [downloaded, setDownloaded] = useState(held.downloaded)
  const [failure, setFailure] = useState('')
  const [busy, setBusy] = useState(false)
  // What was chosen to sign in with, in memory only.
  const password = useRef('')
  const options = () => ({ headers: { 'X-Setup-Code': held.code } })
  // A damaged database has nothing to show but why, which is past the code too.
  const open = !!view && (!!view.old || !!view.error || view.state !== 'waiting')

  const look = async () => setView(await getUpgrade(http, options()))
  const run = async (work: () => Promise<void>) => {
    setBusy(true)
    setFailure('')
    try { await work() } catch (e) {
      setFailure(e instanceof Failed && e.code === 'setup_code' ? t('That setup code isn’t right. Check it and type it again.') : why(e))
    }
    setBusy(false)
  }
  // A page drawn again carries on with the code already typed.
  useEffect(() => { if (held.code) void run(look) }, []) // eslint-disable-line react-hooks/exhaustive-deps
  useWhile(view?.state === 'running', 1000, () => { look().catch(() => {}) })

  const unlock = (e: FormEvent) => {
    e.preventDefault()
    if (!code.trim()) { setFailure(t('Type the setup code. Where to find it is just below.')); return }
    held.code = code.trim()
    void run(look)
  }
  const download = () => run(async () => {
    const zip = await (await http.raw('GET', '/upgrade/download', undefined, options())).blob()
    const link = document.createElement('a')
    link.href = URL.createObjectURL(zip)
    link.download = 'wittymediaserver-old-data.zip'
    link.click()
    window.setTimeout(() => URL.revokeObjectURL(link.href), 60_000)
    held.downloaded = true
    setDownloaded(true)
  })
  const signIn = (name: string) => run(async () => {
    const made = await createSession(http, { name, password: password.current, device: deviceName(navigator.userAgent, LIMITS.Credentials.device.maxLength) })
    password.current = ''
    Object.assign(held, { code: '', downloaded: false })
    await keep(made)
    done()
  })

  const failed = failure && <div className="error su-gap" role="alert">{failure}</div>
  const startFresh = <Button variant="ghost" onClick={fresh}>{t('Start fresh')}</Button>

  if (!open) {
    return (
      <form onSubmit={unlock} noValidate className="su-narrow">
        <Head title={t('We found your earlier server')} lead={t('Its data is on this computer. You can bring it over, and the old files stay exactly as they are.')} />
        <div className="oobe-form su-form">
          <Field label={t('Setup code')} required>
            <Input className="mono" value={code} onChange={(e) => setCode(e.target.value)} maxLength={LIMITS.FirstAccount.setupCode.maxLength} autoComplete="off" autoCapitalize="characters" spellCheck={false} />
          </Field>
          <div className="su-where">
            <p>{t('The code proves that this server and its old data are yours.')}</p>
            <p>{t('On the server’s computer, open setup-code.txt in the server’s data folder. In Docker: docker logs wittymediaserver')}</p>
          </div>
        </div>
        {failed}
        <div className="oobe-actions su-actions">
          {startFresh}
          <Button type="submit" variant="primary" size="big" busy={busy}>{t('Continue')}</Button>
        </div>
      </form>
    )
  }

  if (view.state === 'running') {
    const words = view.step === 'scanning' ? t('Looking through your libraries…') : view.step === 'saving' ? t('Bringing your things in…') : t('Getting ready…')
    return (
      <div className="su-narrow" role="status">
        <Head title={t('Bringing it over')} lead={t('A large collection takes a while. You can leave this page open.')} />
        <p>{words}</p>
        <Bar value={view.step === 'scanning' && view.total ? ((view.done ?? 0) / view.total) * 100 : undefined} label={t('How far it is')} />
      </div>
    )
  }

  if (view.state === 'done' && view.report) {
    return (
      <>
        <Report report={view.report} />
        {failed}
        <div className="oobe-actions su-actions">
          <span />
          {password.current
            ? <Button variant="primary" size="big" busy={busy} onClick={() => void signIn(view.report!.adminName)}>{t('Continue setting up')}</Button>
            : <Button variant="primary" size="big" onClick={() => window.location.assign('/')}>{t('Sign in')}</Button>}
        </div>
      </>
    )
  }

  if (!view.old) {
    return (
      <div className="su-narrow">
        <Head title={t('The old data can’t be brought over')} lead={view.error} />
        <p>{t('A copy of what is there can still be downloaded.')}</p>
        {failed}
        <div className="oobe-actions su-actions">
          {startFresh}
          <Button size="big" busy={busy} onClick={() => void download()}>{t('Download your old settings')}</Button>
        </div>
      </div>
    )
  }

  if (!downloaded) {
    const old = view.old
    return (
      <>
        <Head title={t('Download your old settings')} lead={t('One file with a copy of the old database and settings, to keep just in case.')} />
        <div className="su-old">
          <section>
            <h2><bdi>{old.serverName}</bdi></h2>
            <ul className="su-counts">
              <li>{tn('{count} library', '{count} libraries', old.libraries.length)}</li>
              <li>{tn('{count} title', '{count} titles', old.titles)}</li>
              <li>{tn('{count} person', '{count} people', old.people)}</li>
            </ul>
          </section>
          <section>
            <p>{t('It holds account data. Keep it private.')}</p>
            <Button variant="primary" size="big" busy={busy} onClick={() => void download()}>{t('Download your old settings')}</Button>
            <Button size="big" onClick={() => { held.downloaded = true; setDownloaded(true) }}>{t('Continue without downloading')}</Button>
          </section>
        </div>
        {failed}
        <div className="oobe-actions su-actions">{startFresh}<span /></div>
      </>
    )
  }

  return (
    <Choose old={view.old} error={view.state === 'failed' ? view.error : undefined} busy={busy} failure={failed} startFresh={startFresh}
      back={() => { held.downloaded = false; setDownloaded(false) }}
      start={(body) => run(async () => {
        password.current = body.password
        await startUpgrade(http, body, options())
        await look()
      })} />
  )
}

type Start = Parameters<typeof startUpgrade>[1]

function Choose({ old, error, busy, failure, startFresh, back, start }: {
  old: UpgradeOld; error?: string; busy: boolean; failure: ReactNode; startFresh: ReactNode; back: () => void; start: (body: Start) => Promise<void>
}) {
  const [parts, setParts] = useState({ settings: true, people: true, libraries: true, history: true })
  const [admin, setAdmin] = useState(old.administrators[0]?.person ?? '')
  const [name, setName] = useState('')
  const [password, setPassword] = useState('')
  const [again, setAgain] = useState('')
  const [problems, setProblems] = useState<{ name?: string; password?: string; again?: string }>({})
  // Where a folder that isn't there is now, and the libraries to leave out.
  const [moved, setMoved] = useState<Record<string, string>>({})
  const [left, setLeft] = useState<Set<string>>(new Set())
  const form = useRef<HTMLFormElement>(null)
  const min = LIMITS.UpgradeStart.password.minLength
  const missing = old.libraries.filter((l) => l.supported && l.folders.some((f) => !f.there))
  const unsupported = old.libraries.filter((l) => !l.supported)
  const part = (key: keyof typeof parts) => (on: boolean) => setParts((p) => ({ ...p, [key]: on }))

  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (busy) return
    const found: typeof problems = {}
    if (!admin && !name.trim()) found.name = t('Type a name to sign in with.')
    if (password.length < min) found.password = tn('Your password needs at least {count} character.', 'Your password needs at least {count} characters.', min)
    else if (password !== again) found.again = t('The two passwords are different. Type it again.')
    setProblems(found)
    if (Object.keys(found).length) { focusInvalid(form.current); return }
    const folders = missing.flatMap((l) => l.folders.filter((f) => !f.there && moved[l.library + f.path]?.trim())
      .map((f) => ({ library: l.library, from: f.path, to: moved[l.library + f.path].trim() })))
    void start({
      ...parts, leaveOut: [...left], folders, password,
      ...(admin ? { admin } : {}),
      adminName: old.administrators.find((a) => a.person === admin)?.name || name.trim(),
    })
  }

  return (
    <form ref={form} onSubmit={submit} noValidate>
      <Head title={t('What to bring over')} />
      {error && <div className="error su-gap" role="alert">{t('Nothing was brought over. {why}', { why: error })}</div>}
      <div className="su-old">
        <section>
          <Tick checked={parts.settings} onChange={part('settings')} title={t('Settings')} text={t('The server’s name and colors, language, region and port.')} />
          <Tick checked={parts.people} onChange={part('people')} title={t('People')} text={t('Names, roles and limits.')} />
          <Tick checked={parts.libraries} onChange={part('libraries')} title={t('Libraries and their details')} text={t('Titles, your own changes, chosen artwork and collections.')} />
          <Tick checked={parts.history && parts.people} onChange={part('history')} title={t('Watch history')} text={t('What was watched, positions, ratings and favorites.')} />
        </section>
        <section>
          <h2>{t('Your account')}</h2>
          <p className="muted">{t('Old passwords don’t come over, so choose a new one.')}</p>
          {old.administrators.length > 1 && (
            <Field label={t('Which one are you?')}>
              <Select value={admin} onChange={(e) => setAdmin(e.target.value)} options={old.administrators.map((a) => ({ value: a.person, label: a.name }))} />
            </Field>
          )}
          {old.administrators.length === 1 && <p>{t('Name to sign in with')}: <strong><bdi>{old.administrators[0].name}</bdi></strong></p>}
          {!old.administrators.length && (
            <Field label={t('Name to sign in with')} required error={problems.name}>
              <Input value={name} onChange={(e) => setName(e.target.value)} maxLength={LIMITS.UpgradeStart.adminName.maxLength} autoComplete="username" autoCapitalize="off" spellCheck={false} />
            </Field>
          )}
          <Field label={t('New password')} required error={problems.password} hint={problems.password ? undefined : tn('At least {count} character.', 'At least {count} characters.', min)}>
            <Input type="password" value={password} onChange={(e) => setPassword(e.target.value)} maxLength={LIMITS.UpgradeStart.password.maxLength} autoComplete="new-password" />
          </Field>
          <Field label={t('Type it again')} required error={problems.again}>
            <Input type="password" value={again} onChange={(e) => setAgain(e.target.value)} maxLength={LIMITS.UpgradeStart.password.maxLength} autoComplete="new-password" />
          </Field>
        </section>
      </div>
      {parts.libraries && missing.length > 0 && (
        <section className="su-missing">
          <h2>{t('Folders that aren’t there')}</h2>
          {missing.map((l) => (
            <fieldset key={l.library}>
              <legend><bdi>{l.name}</bdi></legend>
              {!left.has(l.library) && l.folders.filter((f) => !f.there).map((f) => (
                <Field key={f.path} label={t('Where is {folder} now?', { folder: f.path })}>
                  <Input className="mono" value={moved[l.library + f.path] ?? ''} onChange={(e) => setMoved((m) => ({ ...m, [l.library + f.path]: e.target.value }))} autoComplete="off" autoCapitalize="off" spellCheck={false} />
                </Field>
              ))}
              <Tick checked={left.has(l.library)} title={t('Leave this library out')}
                onChange={(on) => setLeft((s) => { const n = new Set(s); if (on) n.add(l.library); else n.delete(l.library); return n })} />
            </fieldset>
          ))}
          <p className="muted">{t('A library with no folder that is there is left out.')}</p>
        </section>
      )}
      {unsupported.length > 0 && <p>{t('These libraries are of a kind this server doesn’t have, and stay behind: {names}', { names: unsupported.map((l) => l.name).join(', ') })}</p>}
      {failure}
      <div className="oobe-actions su-actions">
        <Button variant="ghost" onClick={back}>{t('Back')}</Button>
        <span className="su-actions-go">
          {startFresh}
          <Button type="submit" variant="primary" size="big" busy={busy}>{t('Bring it over')}</Button>
        </span>
      </div>
    </form>
  )
}

function Report({ report: r }: { report: UpgradeReport }) {
  const came = [
    tn('{count} library', '{count} libraries', r.libraries),
    tn('{count} person', '{count} people', r.people),
    tn('{count} title found again', '{count} titles found again', r.found),
    tn('Details of {count} title', 'Details of {count} titles', r.details),
    tn('{count} watched title', '{count} watched titles', r.watched),
    tn('{count} place in a title', '{count} places in titles', r.positions),
    tn('{count} rating', '{count} ratings', r.ratings),
    tn('{count} list', '{count} lists', r.lists),
  ]
  const not = [
    t('Passwords, two-step sign-in and keys. Give everyone else a new password in Settings.'),
    t('Data of modules, channels, recordings, statistics, play history, paired devices, share links and themes.'),
    ...(r.notFound ? [tn('{count} title wasn’t found again. It is looked up anew.', '{count} titles weren’t found again. They are looked up anew.', r.notFound)] : []),
    ...(r.picturesLeft ? [tn('{count} chosen picture couldn’t be brought.', '{count} chosen pictures couldn’t be brought.', r.picturesLeft)] : []),
    ...(r.librariesLeft.length ? [t('Libraries left out: {names}', { names: r.librariesLeft.join(', ') })] : []),
    ...(r.limitsChanged.length ? [t('Look over the limits of: {names}', { names: r.limitsChanged.join(', ') })] : []),
  ]
  return (
    <>
      <Head title={t('It’s here')} lead={r.port ? t('The server uses your old port, {port}, from its next start.', { port: String(r.port) }) : undefined} />
      <div className="su-old">
        <section><h2>{t('What came over')}</h2><ul>{came.map((x) => <li key={x}>{x}</li>)}</ul></section>
        <section><h2>{t('What didn’t')}</h2><ul>{not.map((x) => <li key={x}>{x}</li>)}</ul></section>
      </div>
    </>
  )
}

/** While the server is asked whether there is anything old here. */
export function Asking({ failed, retry }: { failed: unknown; retry: () => void }) {
  if (!failed) return <Spinner />
  return (
    <div className="su-narrow">
      <p className="error" role="alert">{why(failed)}</p>
      <Button variant="primary" onClick={retry}>{t('Try again')}</Button>
    </div>
  )
}
