// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useRef, useState, type FormEvent, type ReactNode } from 'react'
import { date, t, tn } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input, Select } from '../../ui/Field'
import { ask, Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import {
  forgetBring, getBring, LIMITS, listAccounts, lookAtBring, takeBring, undoBring,
  type Account, type BringCounts, type BringFile, type BringPerson, type BringPreview, type BringRun, type NewAccount, type Role,
} from '../api/client.generated'
import type { Http } from '../api/http'
import { useFormState, useReload } from '../forms'
import { passwordMin } from '../people/rules'
import { roleName } from '../roles'
import { pickFiles, picksFolders } from '../screens/files'
import { useMe, useSession } from '../session'
import { LoadFailed, PageHead, Row, Section, Spinner, Tick } from '../ui/parts'
import { why } from '../words'
import { choose, MOST_NFO, MOST_NFO_TEXT, pathEnd, sameName, trimmed, type From } from './files'
import './bring.css'

// Bringing people's things over from another media server: choose where from, choose the file, look at what is in it, say
// whose is whose, take it in. Until the last step nothing is changed, and that can be undone. In setup and in Settings.

/** The page in Settings. */
export function BringPage() {
  return (
    <>
      <PageHead title={t('Bring your things over')} desc={t('Bring what people watched, where they were, their ratings and their lists from another media server.')} />
      <Bring />
    </>
  )
}

export function Bring() {
  const { http } = useSession()
  const { value, failed, reload, set } = useReload(() => getBring(http))
  const [came, setCame] = useState<BringCounts | null>(null)
  if (failed && !value) return <LoadFailed what={t('Bring your things over')} why={why(failed)} retry={reload} />
  if (!value) return <Spinner />
  const read = (preview: BringPreview | undefined) => { setCame(null); set({ ...value, preview }) }
  return (
    <>
      {came && <Came counts={came} />}
      {value.preview
        ? <Preview key={value.preview.reading} preview={value.preview} again={reload} forget={() => read(undefined)} done={(counts) => { setCame(counts); set({ ...value, preview: undefined }); reload() }} />
        : <Choose read={read} />}
      {value.runs.length > 0 && <Runs runs={value.runs} changed={() => { setCame(null); reload() }} />}
    </>
  )
}

// ---------------------------------------------------------------- choosing the file

type Steps = { label: string; steps: ReactNode[] }
const Places = ({ places }: { places: [string, string][] }) => (
  <ul className="bring-places">{places.map(([system, path]) => <li key={system}>{system}: <code>{path}</code></li>)}</ul>
)

/** The names a person knows their server by, and where each keeps its file. File and folder names are the same in every language. */
const sources = (): Record<From, Steps> => ({
  sections: { label: 'Plex', steps: [
    t('Stop the other server, so that its file is complete.'),
    <>{t('Open the folder where it keeps its databases:')}
      <Places places={[
        ['Windows', '%LOCALAPPDATA%\\Plex Media Server\\Plug-in Support\\Databases'],
        ['Mac', '~/Library/Application Support/Plex Media Server/Plug-in Support/Databases'],
        ['Linux', '/var/lib/plexmediaserver/Library/Application Support/Plex Media Server/Plug-in Support/Databases'],
      ]} /></>,
    t('Copy {file} to this device. Then you can start the other server again.', { file: 'com.plexapp.plugins.library.db' }),
    t('Choose the copy here.'),
  ] },
  items: { label: 'Jellyfin', steps: [
    t('Stop the other server, so that its file is complete.'),
    <>{t('Open the folder where it keeps its databases:')}
      <Places places={[
        ['Windows', '%PROGRAMDATA%\\Jellyfin\\Server\\data'],
        ['Linux', '/var/lib/jellyfin/data'],
        ['Docker', '/config/data'],
      ]} /></>,
    t('Copy {file} to this device, and {other} too if there is one. Then you can start the other server again.', { file: 'jellyfin.db', other: 'library.db' }),
    t('Choose the copies here, both at once if there are two.'),
  ] },
  player: { label: 'Kodi', steps: [
    t('Close the player, so that its file is complete.'),
    <>{t('Open the folder where it keeps its databases:')}
      <Places places={[
        ['Windows', '%APPDATA%\\Kodi\\userdata\\Database'],
        ['Mac', '~/Library/Application Support/Kodi/userdata/Database'],
        ['Linux', '~/.kodi/userdata/Database'],
      ]} /></>,
    t('Copy the file whose name starts with {file} to this device. If there are several, take the one with the highest number.', { file: 'MyVideos' }),
    t('Choose the copy here.'),
  ] },
  list: { label: t('Another server or website (a CSV or JSON file)'), steps: [
    t('Export what you watched or rated there as a CSV or JSON file, or make a table yourself in a spreadsheet and save it as CSV.'),
    t('The first line names the columns. A title is enough; Year, Show, Season, Episode, Watched at, Position, Rating, User and List help.'),
    t('Choose the file here.'),
  ] },
  sidecars: { label: t('.nfo files beside your media'), steps: [
    t('Some programs write what you watched into the .nfo files beside your movies and shows.'),
    t('Choose the folder with your media. Only the .nfo files in it are read, and only what they say about watching, ratings and collections is sent to your server.'),
  ] },
})

const sendFile = async (http: Http, body: Blob) => ((await http.upload('POST', '/bring/files', body, 'application/octet-stream')).json() as Promise<BringFile>)

/** The .nfo files of a folder that say what somebody did, as one file. */
async function gather(files: File[]): Promise<Blob | null> {
  const found: { path: string; text: string }[] = []
  let size = 0
  for (const f of files) {
    if (!f.name.toLowerCase().endsWith('.nfo') || f.size > MOST_NFO) continue
    const text = trimmed(await f.text())
    if (!text) continue
    size += text.length
    if (size > MOST_NFO_TEXT) throw new Error(t('There are too many .nfo files in this folder. Choose a smaller folder, one after the other.'))
    found.push({ path: pathEnd(f.webkitRelativePath || f.name), text })
  }
  return found.length ? new Blob([JSON.stringify({ format: 'nfo-files-1', files: found })]) : null
}

function Choose({ read }: { read: (preview: BringPreview) => void }) {
  const { http } = useSession()
  const [from, setFrom] = useState<From | ''>('')
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState('')
  const all = sources()
  const folders = picksFolders()

  const go = async (folder: boolean) => {
    if (!from || busy) return
    setFailure('')
    const files = await pickFiles(folder)
    if (!files.length) return
    setBusy(true)
    try {
      let send: Blob[]
      if (from === 'sidecars') {
        const one = await gather(files)
        if (!one) { setFailure(t('None of the .nfo files in this folder say what was watched or rated, so there is nothing to bring over.')); return }
        send = [one]
      } else {
        const chosen = choose(from, files)
        if (chosen.problem === 'none') { setFailure(t('The file named in the steps isn’t among these. Check the folder and choose again.')); return }
        if (chosen.problem === 'running') { setFailure(t('The other server was still running when these were copied, so the newest things are missing from them. Stop it, copy the files again, and choose the new copies.')); return }
        send = chosen.send
      }
      const tickets: string[] = []
      for (const file of send) tickets.push((await sendFile(http, file)).file)
      read(await lookAtBring(http, { files: tickets }))
    } catch (e) { setFailure(why(e)) } finally { setBusy(false) }
  }

  return (
    <Section title={t('Where are you coming from?')} desc={t('You choose a file, see what is in it, and decide. Nothing changes until you say so, and you can undo it.')}>
      <Field label={t('Coming from')}>
        <Select value={from} disabled={busy} onChange={(e) => { setFrom(e.target.value as From | ''); setFailure('') }}
          options={[{ value: '', label: t('Choose…') }, ...(Object.keys(all) as From[]).map((k) => ({ value: k, label: all[k].label }))]} />
      </Field>
      {from && (
        <>
          <ol className="bring-steps">{all[from].steps.map((s, i) => <li key={i}>{s}</li>)}</ol>
          <p className="muted">{t('Passwords and sign-in keys in the file are never read or kept, and the file is deleted from your server as soon as it has been read.')} <a href="/help/bring-your-things" target="_blank" rel="noopener">{t('More about this')}<span className="sr-only"> {t('(opens in a new tab)')}</span></a></p>
          <div className="bring-go">
            {from !== 'sidecars' && <Button variant="primary" busy={busy} onClick={() => void go(false)}>{t('Choose a file')}</Button>}
            {from !== 'list' && folders && <Button variant={from === 'sidecars' ? 'primary' : 'default'} busy={busy} onClick={() => void go(true)}>{t('Choose a folder')}</Button>}
            {from === 'sidecars' && !folders && <p>{t('This device can’t choose a folder. Open this page on a computer.')}</p>}
          </div>
        </>
      )}
      <p role="status">{busy && t('Sending and reading the file. A large one takes a few minutes.')}</p>
      {failure && <div className="error" role="alert">{failure}</div>}
    </Section>
  )
}

// ---------------------------------------------------------------- what is in it

const SKIP = 'skip', MAKE = 'make'

const has = (p: Pick<BringPerson, 'watched' | 'started' | 'rated' | 'lists'>) => [
  p.watched > 0 && tn('{count} title watched', '{count} titles watched', p.watched),
  p.started > 0 && tn('{count} title started', '{count} titles started', p.started),
  p.rated > 0 && tn('{count} rating', '{count} ratings', p.rated),
  p.lists > 0 && tn('{count} list', '{count} lists', p.lists),
].filter(Boolean).join(' · ')

function Preview({ preview, again, forget, done }: { preview: BringPreview; again: () => void; forget: () => void; done: (counts: BringCounts) => void }) {
  const { http } = useSession()
  const me = useMe()
  const accounts = useReload(() => listAccounts(http))
  // What was chosen for each person; until then, the account of the same name, or for one person alone your own.
  const [chosen, setChosen] = useState<Record<number, string>>({})
  const [make, setMake] = useState<Record<number, NewAccount>>({})
  const [making, setMaking] = useState<BringPerson | null>(null)
  const [what, setWhat] = useState({ watched: true, positions: true, ratings: true, lists: true })
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState('')
  const [unchosen, setUnchosen] = useState(false)
  const list = useRef<HTMLDivElement>(null)
  if (accounts.failed && !accounts.value) return <LoadFailed what={t('People')} why={why(accounts.failed)} retry={accounts.reload} />
  if (!accounts.value) return <Spinner />
  const known = accounts.value.accounts
  const to = (p: BringPerson) => chosen[p.person] ?? (sameName(p.name, known) || (preview.people.length === 1 ? me.id : ''))
  const nameOf = (p: BringPerson) => p.name || (preview.people.length === 1 ? t('The person who used it') : t('Person {n}', { n: p.person + 1 }))
  const between = preview.people.reduce((n, p) => n + p.between, 0)

  const take = async () => {
    setFailure('')
    if (preview.people.some((p) => !to(p))) {
      setUnchosen(true)
      setFailure(t('Choose for each person whose things they become here, or leave them behind.'))
      requestAnimationFrame(() => list.current?.querySelector<HTMLElement>('select[aria-invalid="true"]')?.focus())
      return
    }
    setBusy(true)
    try {
      const people = preview.people.filter((p) => to(p) !== SKIP).map((p) => (to(p) === MAKE ? { person: p.person, make: make[p.person] } : { person: p.person, account: to(p) }))
      const counts = await takeBring(http, { reading: preview.reading, people, ...what })
      setMake({})
      done(counts)
    } catch (e) { setFailure(why(e)); setBusy(false) }
  }
  const drop = async () => { try { await forgetBring(http); forget() } catch (e) { toast(why(e), { tone: 'danger' }) } }
  const pick = (p: BringPerson, value: string) => { if (value === MAKE) setMaking(p); else setChosen({ ...chosen, [p.person]: value }) }
  const options = (p: BringPerson) => [
    { value: '', label: t('Choose…') },
    ...known.map((a: Account) => ({ value: a.id, label: a.displayName || a.name })),
    { value: MAKE, label: make[p.person] ? t('New account: {name}', { name: make[p.person].name }) : t('Make a new account…') },
    { value: SKIP, label: t('Leave behind') },
  ]

  return (
    <>
      <Section title={t('What is in the file')} desc={t('Nothing has been changed yet.')} actions={<><Button size="sm" onClick={again}>{t('Check again')}</Button><Button size="sm" onClick={() => void drop()}>{t('Choose another file')}</Button></>}>
        <Row label={tn('{count} title is in your libraries', '{count} titles are in your libraries', preview.foundCount)} desc={t('These are what comes over.')} />
        <Titles names={preview.found} count={preview.foundCount} label={t('Show the titles that are here')} />
        {preview.missingCount > 0 && <>
          <Row label={tn('{count} title isn’t', '{count} titles aren’t', preview.missingCount)} desc={t('They stay behind. If your libraries are still being scanned, wait until that is done and press Check again. A title can also be missing because two here have the same name.')} />
          <Titles names={preview.missing} count={preview.missingCount} label={t('Show the titles that aren’t')} />
        </>}
      </Section>
      {preview.people.length > 0 && (
        <Section title={t('Whose is whose?')} desc={t('Choose the account here that gets each person’s things. Passwords don’t come over: a new account gets one from you.')}>
          {preview.namesMissing && <p className="muted">{t('The file with people’s names wasn’t chosen. To see the names, press Choose another file and choose {file} as well.', { file: 'jellyfin.db' })}</p>}
          <div ref={list}>
            {preview.people.map((p) => (
              <Row key={p.person} label={<bdi>{nameOf(p)}</bdi>} desc={has(p)}>
                <Select aria-label={t('Whose things {name}’s become', { name: nameOf(p) })} aria-invalid={unchosen && !to(p) ? true : undefined} value={to(p)} disabled={busy} onChange={(e) => pick(p, e.target.value)} options={options(p)} />
              </Row>
            ))}
          </div>
        </Section>
      )}
      <Section title={t('What to bring')}>
        <div className="bring-ticks">
          <Tick checked={what.watched} onChange={(watched) => setWhat({ ...what, watched })} title={t('What was watched, and when')} />
          <Tick checked={what.positions} onChange={(positions) => setWhat({ ...what, positions })} title={t('Where people stopped')} />
          <Tick checked={what.ratings} onChange={(ratings) => setWhat({ ...what, ratings })} title={t('Ratings')}
            text={t('A rating of 7 or more out of 10 becomes a like, and 4 or less a dislike.') + (between ? ' ' + tn('{count} in between stays behind.', '{count} in between stay behind.', between) : '')} />
          <Tick checked={what.lists} onChange={(lists) => setWhat({ ...what, lists })} title={t('Lists and collections')}
            text={preview.sharedLists ? tn('{count} collection is everybody’s, and becomes a shared one of yours.', '{count} collections are everybody’s, and become shared ones of yours.', preview.sharedLists) : undefined} />
        </div>
        <p className="muted">{t('What is here already stays: nothing watched becomes unwatched, a newer place in a title is kept, and so are likes and dislikes given here.')}</p>
        {failure && <div className="error" role="alert">{failure}</div>}
        <div className="bring-go"><Button variant="primary" busy={busy} disabled={!preview.foundCount || !Object.values(what).some(Boolean)} onClick={() => void take()}>{t('Bring these over')}</Button></div>
      </Section>
      {making && <MakeDialog person={making} was={make[making.person]} close={() => setMaking(null)} made={(account) => { setMake({ ...make, [making.person]: account }); setChosen({ ...chosen, [making.person]: MAKE }); setMaking(null) }} />}
    </>
  )
}

function Titles({ names, count, label }: { names: string[]; count: number; label: string }) {
  if (!names.length) return null
  return (
    <details>
      <summary>{label}</summary>
      <ul className="bring-titles" tabIndex={0} aria-label={label}>
        {names.map((n, i) => <li key={i}><bdi>{n}</bdi></li>)}
        {count > names.length && <li className="muted">{tn('and {count} more', 'and {count} more', count - names.length)}</li>}
      </ul>
    </details>
  )
}

/** An account that is made when the things are taken in, so that undoing takes it away again. Its password is set here, as for any new account. */
function MakeDialog({ person, was, close, made }: { person: BringPerson; was?: NewAccount; close: () => void; made: (account: NewAccount) => void }) {
  const [name, setName] = useState(was?.name ?? person.name?.slice(0, LIMITS.NewAccount.name.maxLength) ?? '')
  const [role, setRole] = useState<Role>(was?.role ?? 'adult')
  const [password, setPassword] = useState('')
  const [show, setShow] = useState(false)
  const [tap, setTap] = useState(false)
  const f = useFormState<'name' | 'password'>()
  const min = passwordMin(role)
  const young = role === 'kids' || role === 'guest'
  const tapping = young && tap
  const submit = (e: FormEvent) => {
    e.preventDefault()
    const found: { name?: string; password?: string } = {}
    if (!name.trim()) found.name = t('Type a name to sign in with.')
    if (!tapping && password.length < min) found.password = t('The password needs at least {n} characters.', { n: min })
    if (f.check(found)) made({ name: name.trim(), role, ...(tapping ? {} : { password }) })
  }
  return (
    <Dialog title={t('Make a new account')} size="sm" onClose={close}>
      <form ref={f.form} className="ui-dialog-form" noValidate onSubmit={submit}>
        <Field label={t('Name to sign in with')} required error={f.problems.name}>
          <Input value={name} onChange={(e) => setName(e.target.value)} maxLength={LIMITS.NewAccount.name.maxLength} autoComplete="off" autoCapitalize="off" spellCheck={false} />
        </Field>
        <Field label={t('Kind of account')} hint={role === 'kids' ? t('Starts out safe for a child: at home only, with screen time and a bedtime. An adult can look after it.') : undefined}>
          <Select value={role} onChange={(e) => setRole(e.target.value as Role)} options={(['adult', 'kids', 'guest'] as Role[]).map((r) => ({ value: r, label: roleName(r) }))} />
        </Field>
        {young && <Tick checked={tap} onChange={setTap} title={t('No password')} text={t('They sign in with a tap, on the home network only.')} />}
        {!tapping && <>
          <Field label={t('Password')} required error={f.problems.password} hint={t('Choose a new one. The one from the other server isn’t taken over.')}>
            <Input type={show ? 'text' : 'password'} value={password} onChange={(e) => setPassword(e.target.value)} maxLength={LIMITS.NewAccount.password.maxLength} autoComplete="new-password" />
          </Field>
          <Tick checked={show} onChange={setShow} title={t('Show what I’m typing')} />
        </>}
        <p className="muted">{t('The account is made when you bring the things over.')}</p>
        <div className="actions app-actions"><Button variant="ghost" onClick={close}>{t('Cancel')}</Button><Button type="submit" variant="primary">{t('Use this account')}</Button></div>
      </form>
    </Dialog>
  )
}

// ---------------------------------------------------------------- what came of it

const came = (c: BringCounts) => [
  c.watched > 0 && tn('{count} title watched', '{count} titles watched', c.watched),
  c.positions > 0 && tn('{count} place in a title', '{count} places in titles', c.positions),
  c.ratings > 0 && tn('{count} like or dislike', '{count} likes and dislikes', c.ratings),
  c.lists > 0 && tn('{count} new list', '{count} new lists', c.lists),
  c.listed > 0 && tn('{count} title put into lists', '{count} titles put into lists', c.listed),
  c.accounts > 0 && tn('{count} new account', '{count} new accounts', c.accounts),
].filter(Boolean).join(' · ')

function Came({ counts }: { counts: BringCounts }) {
  const words = came(counts)
  return (
    <Section title={words ? t('Your things are here') : t('Nothing new came over')}>
      <div role="status">
        <p>{words || t('Everything in the file was here already.')}</p>
        {counts.kept > 0 && <p className="muted">{tn('{count} thing was here already or was newer here, and stayed as it was.', '{count} things were here already or were newer here, and stayed as they were.', counts.kept)}</p>}
        {counts.listsLeft > 0 && <p className="muted">{tn('{count} list was left behind: its owner has as many as an account can have.', '{count} lists were left behind: their owner has as many as an account can have.', counts.listsLeft)}</p>}
      </div>
    </Section>
  )
}

function Runs({ runs, changed }: { runs: BringRun[]; changed: () => void }) {
  const { http } = useSession()
  const [busy, setBusy] = useState('')
  const when = (r: BringRun) => date(r.at, { dateStyle: 'medium', timeStyle: 'short' })
  const undo = async (r: BringRun) => {
    if (!await ask({
      title: t('Undo what was brought over on {date}?', { date: when(r) }),
      body: t('Everything it added is removed, and what it changed goes back to what it was. What people watched, rated or changed here since stays. New accounts that nobody has used are removed too.'),
      confirm: t('Undo it'), danger: true,
    })) return
    setBusy(r.id)
    try {
      const u = await undoBring(http, r.id)
      toast(u.kept ? tn('Undone. {count} thing stayed, because it was changed since.', 'Undone. {count} things stayed, because they were changed since.', u.kept) : t('Undone'))
      changed()
    } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy('') }
  }
  return (
    <Section title={t('Brought over before')}>
      {runs.map((r) => (
        <Row key={r.id} label={when(r)} desc={came(r.counts)}>
          {r.undoneAt ? <span className="muted">{t('Undone')}</span> : <Button size="sm" busy={busy === r.id} disabled={!!busy} onClick={() => void undo(r)} aria-label={t('Undo what was brought over on {date}', { date: when(r) })}>{t('Undo')}</Button>}
        </Row>
      ))}
    </Section>
  )
}
