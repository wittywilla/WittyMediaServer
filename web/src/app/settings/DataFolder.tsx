// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useState } from 'react'
import { num, t, tn, tx } from '../../i18n'
import { fileSizeText } from '../../sizeText'
import { Button } from '../../ui/Button'
import { Field, Input } from '../../ui/Field'
import { Notice } from '../../ui/Notice'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import {
  cancelDataMove, checkDataLocation, deleteOldData, getDataLocation, getDataMoveProgress, moveData,
  type DataChoice, type DataLocation, type DataPlaceChoice, type DataPlaceOption, type DataTarget,
} from '../api/client.generated'
import { FolderPicker } from '../FolderPicker'
import { useReload } from '../forms'
import { mayMove, moveStep, startMoving, type Moving } from '../report/moveModel'
import { useSession } from '../session'
import { Bar, LoadFailed, PageHead, Row, Section, Spinner } from '../ui/parts'
import { why } from '../words'

// Where the server keeps what is its own, and moving it. A move happens while the server starts again: it copies, checks
// the copy, and only then uses it. The old folder stays until someone deletes it here.

// What decided where the data is.
function chosenWords(by: DataLocation['chosenBy']): string {
  switch (by) {
    case 'default': return t('This system’s usual place.')
    case 'file': return t('Set in the settings file.')
    case 'environment': return t('Set by an environment variable.')
    case 'command': return t('Set on the command line.')
    case 'moved': return t('Chosen during setup or here in Settings.')
    case 'portable': return t('A portable server keeps it in its own folder.')
    case 'install': return t('Data was found in the folder the program is installed in.')
    case 'container': return t('The container’s own volume.')
    case 'service': return t('The folder of the installed service.')
    default: return ''
  }
}

const placeName = (choice: DataPlaceChoice): string =>
  choice === 'documents' ? t('The Documents folder') : choice === 'install' ? t('The folder the program is installed in') : t('A folder of your own')

export function DataFolder() {
  const { http } = useSession()
  const { value: view, failed, reload } = useReload(() => getDataLocation(http))
  const [moving, setMoving] = useState<Moving | null>(null)
  const title = t('Data folder')
  const head = <PageHead title={title} desc={t('Where this server keeps everything that’s its own. Your media stays in its libraries’ folders.')} />

  // While it moves the server answers only this. One ask at a time.
  const going = !!moving && moving.phase !== 'done' && moving.phase !== 'failed'
  useEffect(() => {
    if (!going) return
    let live = true
    let timer = 0
    const look = async () => {
      const answer = await getDataMoveProgress(http).catch(() => null)
      if (!live) return
      setMoving((was) => was && moveStep(was, answer))
      timer = window.setTimeout(() => void look(), 1000)
    }
    timer = window.setTimeout(() => void look(), 1000)
    return () => { live = false; window.clearTimeout(timer) }
  }, [going, http])
  const ended = moving?.phase
  useEffect(() => { if (ended === 'done') reload() }, [ended, reload])

  if (moving && going) return <>{head}<Progress moving={moving} /></>
  if (!view) return <>{head}{failed ? <LoadFailed what={title} why={why(failed)} retry={reload} /> : <Spinner />}</>

  const cancel = async () => {
    try { await cancelDataMove(http); toast(t('The move was cancelled')); reload() } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  const removeOld = async () => {
    const yes = await ask({
      title: t('Delete the old copy?'),
      body: t('What was copied out of {folder} is deleted for good. Anything else in that folder stays. This can’t be undone.', { folder: view.old ?? '' }),
      confirm: t('Delete it'), danger: true,
    })
    if (!yes) return
    // The server asks for the password before it does this.
    try { await deleteOldData(http); toast(t('The old copy is deleted')); reload() } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  const here = view.options.find((o) => o.current)
  return (
    <>
      {head}
      {moving?.phase === 'done' && <Notice tone="ok" title={t('Your data is in its new folder')}>{t('The old copy stays until you delete it here.')}</Notice>}
      {moving?.phase === 'failed' && <div className="error" role="alert">{t('The move didn’t happen, and your data stayed where it was.')} {moving.error && tx(moving.error)}</div>}
      <Section title={t('Where it is now')}>
        <Row label={t('Folder')} desc={<><span className="app-paths"><bdi>{view.path}</bdi></span>{chosenWords(view.chosenBy)}</>} />
        <Row label={t('Size')} desc={tn('{size} in {n} file', '{size} in {n} files', view.files, { size: fileSizeText(view.bytes), n: num(view.files) })} />
        {here?.freeBytes !== undefined && <Row label={t('Room left there')} desc={fileSizeText(here.freeBytes)} />}
        {view.apart.length > 0 && <Row label={t('Kept apart')} desc={<>{t('Set outside the data folder, so a move leaves them where they are.')}{view.apart.map((d) => <span key={d} className="app-paths"><bdi>{d}</bdi></span>)}</>} />}
        {view.syncedBy && <Notice tone="warn" title={t('Synced by {program}', { program: view.syncedBy })}>{t('A folder that is copied to the cloud while the server writes in it can be damaged. Move the data somewhere else.')}</Notice>}
        {view.last && !view.last.ok && moving?.phase !== 'failed' && <Notice tone="danger" title={t('The last move didn’t happen')}>{view.last.error && tx(view.last.error)} {t('Your data stayed where it was.')}</Notice>}
        {view.old && (
          <Row label={t('The old copy')} desc={<>{t('Kept in case you need it. Delete it once you’re happy everything works.')}<span className="app-paths"><bdi>{view.old}</bdi></span></>}>
            <Button variant="danger" onClick={() => void removeOld()}>{t('Delete old copy')}</Button>
          </Row>
        )}
        {view.waiting && <Notice tone="info" title={t('A move is waiting')} action={<Button onClick={() => void cancel()}>{t('Cancel it')}</Button>}>{t('To {folder}, the next time the server starts.', { folder: view.waiting })}</Notice>}
      </Section>
      <Move key={view.path + (view.waiting ?? '')} view={view} started={setMoving} already={reload} />
    </>
  )
}

function Progress({ moving }: { moving: Moving }) {
  const words = moving.phase === 'copying' ? t('Copying your data and checking the copy…') : t('The server is starting again…')
  return (
    <Section title={t('Moving your data')}>
      <div className="app-pad" role="status">
        <p>{words} {t('Don’t turn the computer off. This page goes on by itself.')}</p>
        <Bar label={words} value={moving.phase === 'copying' && moving.total > 0 ? Math.floor((100 * moving.done) / moving.total) : undefined} />
        {moving.phase === 'copying' && moving.total > 0 && <p className="muted">{t('{done} of {total}', { done: fileSizeText(moving.done), total: fileSizeText(moving.total) })}</p>}
      </div>
    </Section>
  )
}

function Move({ view, started, already }: { view: DataLocation; started: (m: Moving) => void; already: () => void }) {
  const { http } = useSession()
  const [place, setPlace] = useState<DataPlaceChoice>('custom')
  const [path, setPath] = useState('')
  const [picking, setPicking] = useState(false)
  const [checked, setChecked] = useState<{ choice: DataChoice; target: DataTarget } | null>(null)
  const [problem, setProblem] = useState('')
  const [busy, setBusy] = useState(false)
  const choice: DataChoice = place === 'custom' ? { choice: place, path: path.trim() } : { choice: place }
  const ready = place !== 'custom' || !!path.trim()

  useEffect(() => {
    setChecked(null); setProblem('')
    if (!view.movable || !ready) return
    let live = true
    const asked: DataChoice = place === 'custom' ? { choice: place, path: path.trim() } : { choice: place }
    const timer = window.setTimeout(() => {
      checkDataLocation(http, asked).then((target) => { if (live) setChecked({ choice: asked, target }) }, (e) => { if (live) setProblem(why(e)) })
    }, 400)
    return () => { live = false; window.clearTimeout(timer) }
  }, [http, view.movable, place, path, ready])

  if (!view.movable) return <Section title={t('Move it')}><Notice tone="info">{view.why ? tx(view.why) : t('The data folder can’t be moved from here.')}</Notice></Section>

  const go = async () => {
    if (!checked || !mayMove(view, choice, checked)) return
    const yes = await ask({
      title: t('Move your data?'),
      body: t('The server stops what it’s doing and starts again, copies {size} to {folder}, checks the copy, and uses it from then on. Anyone watching is interrupted until it’s done. The old copy stays until you delete it here.', { size: fileSizeText(view.bytes), folder: checked.target.path }),
      confirm: t('Move it'),
    })
    if (!yes) return
    setBusy(true); setProblem('')
    try {
      const made = await moveData(http, choice)
      if (made.restarting) started(startMoving(made.path, view))
      else { toast(t('Your data is in that folder already.')); already() }
    } catch (e) { setProblem(why(e)) } finally { setBusy(false) }
  }
  const option = (o: DataPlaceOption) => (
    <label key={o.choice}>
      <input type="radio" name="data-place" checked={place === o.choice} disabled={!o.available && o.choice !== 'custom'} onChange={() => setPlace(o.choice)} />{' '}
      <span>
        <b>{placeName(o.choice)}</b>{o.current && <> <span className="set-pill">{t('Where it is now')}</span></>}
        {o.choice !== 'custom' && o.path && <span className="app-radio-more"><bdi>{o.path}</bdi></span>}
        {!o.available && o.why && <span className="app-radio-more">{tx(o.why)}</span>}
        {o.syncedBy && <span className="app-radio-more">{t('Synced by {program}', { program: o.syncedBy })}</span>}
      </span>
    </label>
  )
  const target = checked?.target
  return (
    <Section title={t('Move it')} desc={t('Copy everything to another folder, check the copy, and use it from then on.')}>
      <form className="ui-dialog-form app-pad" noValidate onSubmit={(e) => { e.preventDefault(); void go() }}>
        <fieldset className="app-fieldset app-radios">
          <legend>{t('Where to keep the data')}</legend>
          {view.options.map(option)}
        </fieldset>
        {place === 'custom' && <>
          <Field label={t('Folder')} hint={t('A full path on the server’s computer.')}>
            <Input className="mono" dir="ltr" value={path} spellCheck={false} autoComplete="off" autoCapitalize="off" maxLength={4096} onChange={(e) => setPath(e.target.value)} />
          </Field>
          <div><Button onClick={() => setPicking(true)}>{t('Browse')}</Button></div>
        </>}
        <div role="status">
          {target?.problem && <p className="error">{tx(target.problem)}</p>}
          {target && !target.problem && target.current && <p>{t('Your data is in that folder already.')}</p>}
          {target && !target.problem && !target.current && <p>{t('It can go in {folder}.', { folder: target.path })}{target.freeBytes !== undefined && <> {t('{free} free there.', { free: fileSizeText(target.freeBytes) })}</>}</p>}
          {target?.syncedBy && <p>{t('That folder is copied to the cloud by {program}, which can damage what the server keeps there.', { program: target.syncedBy })}</p>}
        </div>
        {problem && <div className="error" role="alert">{problem}</div>}
        <div><Button type="submit" variant="primary" busy={busy} disabled={!mayMove(view, choice, checked)}>{t('Move data here')}</Button></div>
      </form>
      {picking && <FolderPicker onClose={() => setPicking(false)} onPick={(picked) => { setPicking(false); setPath(picked) }} />}
    </Section>
  )
}
