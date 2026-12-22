// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState, type FormEvent } from 'react'
import { date, num, t } from '../../i18n'
import { Button, LinkButton } from '../../ui/Button'
import { Field, Input } from '../../ui/Field'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { cancelReset, deleteResetCopy, getReset, requestReset, restoreResetCopy, type ResetCopy, type ResetView } from '../api/client.generated'
import { useFormState, useReload } from '../forms'
import { mayReset, RESET_WORD as WORD } from '../report/resetModel'
import { useSession } from '../session'
import { LoadFailed, PageHead, Row, Section, Spinner } from '../ui/parts'
import { why } from '../words'
import { Restarting } from './Restarting'

// Reset: back to a new install, or back to a copy an earlier reset kept. The server does it as it starts, so this page
// waits for it to come back.

const size = (n: number) => (n >= 1 << 30 ? `${num(n / (1 << 30), { minimumFractionDigits: 1, maximumFractionDigits: 1 })} GB` : `${num(Math.max(1, Math.round(n / (1 << 20))))} MB`)

export function Reset() {
  const { http } = useSession()
  const { value: view, failed, reload } = useReload(() => getReset(http))
  const [waiting, setWaiting] = useState('')
  const title = t('Reset this server')
  if (waiting) return <Restarting title={title} words={waiting} late={t('The server hasn’t come back. Start it again by hand: the reset happens as it starts.')} />
  if (!view) return <><PageHead title={title} />{failed ? <LoadFailed what={title} why={why(failed)} retry={reload} /> : <Spinner />}</>

  const cancel = async () => {
    try { await cancelReset(http); toast(t('The reset was cancelled')); reload() } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  return (
    <>
      <PageHead title={title} desc={t('Puts this server back the way it was first installed, so you can set it up from the start.')} />
      {view.last && !view.last.ok && <div className="error" role="alert">{t('The last reset didn’t happen, and nothing was changed: {error}', { error: view.last.error ?? '' })}</div>}
      {view.last?.ok && view.last.notes.map((n) => <p key={n} className="set-note" role="status">{n}</p>)}
      {view.pending && (
        <Section title={t('A reset is waiting')}>
          <Row label={t('It happens the next time this server starts.')}><Button onClick={() => void cancel()}>{t('Cancel it')}</Button></Row>
        </Section>
      )}
      <WhatItDoes view={view} />
      {view.blocked
        ? <Section title={t('This server can’t be reset now')}><div className="app-pad"><div className="error" role="alert">{view.blocked}</div></div></Section>
        : <StartOver view={view} started={setWaiting} waits={reload} />}
      {view.copies.length > 0 && <Copies copies={view.copies} started={setWaiting} changed={reload} />}
    </>
  )
}

function WhatItDoes({ view }: { view: ResetView }) {
  return (
    <Section title={t('What a reset does')} desc={t('Read this first. It applies to everyone who uses this server, not only you.')}>
      <div className="set-prose">
        <p><b>{t('Make a backup first.')}</b> {t('A backup is a ZIP you can keep anywhere, and bring back from first-time setup after a reset. Backups already on this server stay through a reset that keeps a copy; deleting everything deletes them too.')}</p>
        <p><LinkButton size="sm" to="/settings/backup">{t('Go to Backup')}</LinkButton></p>
        <p><b>{t('These go away:')}</b></p>
        <ul>
          <li>{t('Every account and profile, and every device’s sign-in. Apps have to connect again.')}</li>
          <li>{t('The list of libraries, and everything known about what’s in them: watch progress, favourites, ratings, playlists, collections and notes.')}</li>
          <li>{t('All settings and API keys, Remote access, TV tuners, channels and scheduled recordings.')}</li>
          <li>{t('Game saves and saved states, controller profiles, game cores and custom cores.')}</li>
          <li>{t('Installed module versions, logs, reports, and the cache of posters and converted video.')}</li>
          <li>{t('Recordings, if they’re kept in the data folder, which is where they go unless you chose another.')}</li>
        </ul>
        <p><b>{t('These stay, whichever you choose:')}</b> {t('your media files and game files, wherever they are, anything saved beside them such as posters and info files, the program itself and its config file.')}</p>
        <p>{t('Data folder:')} <code>{view.dataDir}</code></p>
        {view.outside.length > 0 && (
          <>
            <p>{t('These folders are set up elsewhere. What’s in them is moved into a before-reset folder inside each, and never deleted, so that’s yours to clear:')}</p>
            <ul className="app-paths">{view.outside.map((o) => <li key={o}>{o}</li>)}</ul>
          </>
        )}
        <p>{t('Anyone watching or playing now is interrupted. To set the server up again from another device, the setup code is shown on the server’s console.')}</p>
      </div>
    </Section>
  )
}

// The server asks for the password, and the code of whoever uses one, before it takes this.
function StartOver({ view, started, waits }: { view: ResetView; started: (words: string) => void; waits: () => void }) {
  const { http } = useSession()
  const [deleting, setDeleting] = useState(false)
  const [typed, setTyped] = useState('')
  const { form, problems, failure, busy, check, send } = useFormState<'confirm'>()
  const submit = async (e: FormEvent) => {
    e.preventDefault()
    if (busy || view.pending || !check(mayReset(view, typed) ? {} : { confirm: t('Type {word} in capitals to confirm.', { word: WORD }) })) return
    await send(['confirm'], async () => {
      const made = await requestReset(http, { confirm: typed, delete: deleting })
      // One that can't start itself again does it the next time somebody starts it.
      if (!made.restarting) { setTyped(''); waits(); return }
      started(deleting ? t('Deleting everything. The server is restarting, which can take a minute.') : t('Resetting. The server is restarting, which can take a minute.'))
    })
  }
  return (
    <Section title={t('Reset')}>
      <form ref={form} className="ui-dialog-form app-pad" noValidate onSubmit={submit}>
        <fieldset className="app-fieldset app-radios">
          <legend>{t('What happens to what’s there now')}</legend>
          <label><input type="radio" name="reset-mode" checked={!deleting} onChange={() => setDeleting(false)} /> <span><b>{t('Keep a copy (recommended)')}</b> {t('It’s all moved into a folder inside the data folder, and you can bring it back from this page. It still takes up disk space.')}</span></label>
          <label><input type="radio" name="reset-mode" checked={deleting} onChange={() => setDeleting(true)} /> <span><b>{t('Delete everything for good')}</b> {t('Copies from earlier resets and backups kept on this server go too. This can’t be undone.')}</span></label>
        </fieldset>
        {deleting && <div className="error" role="alert">{t('Nothing is kept, and this can’t be undone: game saves, watch progress and any recordings in the data folder are gone for good.')}</div>}
        <Field label={t('Type {word} to confirm', { word: WORD })} required error={problems.confirm}>
          <Input autoComplete="off" spellCheck={false} value={typed} maxLength={20} onChange={(e) => setTyped(e.target.value)} />
        </Field>
        {failure && <div className="error" role="alert">{failure}</div>}
        {view.pending && <p className="muted">{t('A reset is waiting already. Cancel it to choose again.')}</p>}
        <div><Button type="submit" variant="danger" busy={busy} disabled={!!view.pending}>{deleting ? t('Delete everything and reset') : t('Reset this server')}</Button></div>
      </form>
    </Section>
  )
}

function Copies({ copies, started, changed }: { copies: ResetCopy[]; started: (words: string) => void; changed: () => void }) {
  const { http } = useSession()
  const [busy, setBusy] = useState('')
  const act = async (what: string, run: () => Promise<void>) => {
    setBusy(what)
    try { await run() } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy('') }
  }
  const bringBack = async (c: ResetCopy) => {
    if (!await ask({ title: t('Bring this copy back?'), body: t('It replaces what’s on this server now, which is kept as another copy. The server restarts.'), confirm: t('Bring it back'), danger: true })) return
    await act('back' + c.name, async () => {
      const made = await restoreResetCopy(http, { copy: c.name })
      if (made.restarting) started(t('Bringing that copy back. The server is restarting, which can take a minute.'))
      else changed()
    })
  }
  const remove = async (c: ResetCopy) => {
    if (!await ask({ title: t('Delete this copy for good?'), body: t('This can’t be undone.'), confirm: t('Delete it'), danger: true })) return
    await act('gone' + c.name, async () => { await deleteResetCopy(http, c.name); toast(t('Copy deleted')); changed() })
  }
  return (
    <Section title={t('Copies from earlier resets')} desc={t('Bringing one back replaces what’s on this server now. What’s there now is kept as another copy.')}>
      {copies.map((c) => {
        const time = date(c.at, { dateStyle: 'medium', timeStyle: 'short' })
        return (
          <Row key={c.name} label={time} desc={size(c.bytes)}>
            <Button size="sm" busy={busy === 'back' + c.name} disabled={!!busy} onClick={() => void bringBack(c)} aria-label={t('Bring back the copy of {time}', { time })}>{t('Bring back')}</Button>
            <Button size="sm" variant="ghost" busy={busy === 'gone' + c.name} disabled={!!busy} onClick={() => void remove(c)} aria-label={t('Delete the copy of {time}', { time })}>{t('Delete')}</Button>
          </Row>
        )
      })}
    </Section>
  )
}
