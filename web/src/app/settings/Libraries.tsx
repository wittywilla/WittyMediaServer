// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The libraries: what each is called, what it holds, the folders it comes from, how it is read, and clearing out what
// was downloaded for it.
import { useEffect, useState } from 'react'
import { Link } from 'react-router-dom'
import { t, tn } from '../../i18n'
import { IconPlus } from '../../icons'
import { Button, LinkButton } from '../../ui/Button'
import { Select, Switch } from '../../ui/Field'
import { Menu } from '../../ui/Menu'
import { Dialog, ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import {
  addLibraryFolders, cancelScan, changeSettings, deleteLibrary, forgetLibraryMetadata, getLibrarySwitches, getScan, getSettings,
  checkLibraryArtwork, listLibraries, purgeLibraryMetadata, setLibraryAutoSpecials, setLibraryMain, setLibraryNfo, setLibraryReadOnly, setLibraryWatch, startScan, updateLibrary,
  type ForgetRequest, type Library, type LibrarySwitches, type ScanMode, type ScanStatus,
} from '../api/client.generated'
import { useChanges } from '../events'
import { useReload } from '../forms'
import { Folders, LibraryForm } from '../libraries'
import { kindName } from '../roles'
import { askBeside } from '../beside'
import { addLibrary } from '../scans'
import { useSession } from '../session'
import { LoadFailed, PageHead, Row, Section, Spinner, Tick } from '../ui/parts'
import { EmptyState } from '../../ui/EmptyState'
import { why } from '../words'
import { useHashTarget } from './form'
import { readModuleMenus, type ModuleMenu } from './moduleMenus'
import { useModuleRun } from './moduleRun'

// The kinds whose scan reads other programs' NFO files.
// The kinds that hold movies or series.
const SPECIALS_KINDS = new Set(['movies', 'shows', 'anime', 'discs'])
const NFO_KINDS = new Set(['movies', 'shows', 'anime', 'discs', 'videos', 'commercials'])

export function Libraries() {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => listLibraries(http))
  useChanges(['libraries'], reload)
  // What modules offer to add, beside a library. Without the list only a library is offered.
  const extra = useReload(() => readModuleMenus(http).then((all) => all.filter((m) => m.menu === 'add'), (): ModuleMenu[] => []))
  useChanges(['module'], extra.reload)
  const module = useModuleRun(t('A module'))
  const libraries = value?.libraries
  // How every library's scan is going, by library.
  const scans = useReload(async () => {
    const list = (await listLibraries(http)).libraries
    const all = await Promise.all(list.map((l) => getScan(http, l.id).then((s) => [l.id, s] as const, () => undefined)))
    return new Map(all.filter((x) => !!x))
  })
  useChanges(['tasks', 'libraries'], scans.reload)
  const scanning = [...(scans.value?.values() ?? [])].some((s) => s.scanning)
  const again = scans.reload
  // Asked again only while there is something to see.
  useEffect(() => {
    if (!scanning) return
    const timer = window.setInterval(() => { if (!document.hidden) again() }, 2000)
    return () => window.clearInterval(timer)
  }, [scanning, again])
  const settings = useReload(() => getSettings(http))
  useChanges(['server'], settings.reload)
  const grouping = settings.value?.values.libraryGrouping === 'separate' ? 'separate' : 'combine'
  // The library being edited, or null for a new one; undefined for none.
  const [editing, setEditing] = useState<Library | null | undefined>(undefined)
  // Whose downloaded details are being removed: one library, or null for every one.
  const [forgetting, setForgetting] = useState<Library | null | undefined>(undefined)
  useHashTarget(!!libraries && !!settings.value)

  const group = async (libraryGrouping: string) => {
    try { settings.set(await changeSettings(http, { values: { libraryGrouping } })); toast(t('Saved')) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }

  return (
    <>
      <PageHead title={t('Libraries')} desc={t('What this server holds: each library has a name, a kind, and the folders on the server’s computer that it comes from.')}
        actions={extra.value?.length
          ? <Menu label={t('Add')} items={[{ key: 'library', label: t('Add a library'), onSelect: () => setEditing(null) }, ...extra.value.map((m) => ({ key: m.module + '.' + m.id, label: m.label, onSelect: () => void module.run(m) }))]}
              trigger={(p) => <Button {...p} variant="primary" busy={module.busy} icon={<IconPlus />}>{t('Add…')}</Button>} />
          : <Button variant="primary" icon={<IconPlus />} onClick={() => setEditing(null)}>{t('Add a library')}</Button>} />
      {module.dialog}
      {settings.value && (
        <Section id="library-grouping">
          <Row label={t('Folders of the same kind')} desc={t('What a folder of a kind you already have a library for does. You can choose otherwise when adding it.')}>
            <Select aria-label={t('Folders of the same kind')} value={grouping} onChange={(e) => void group(e.target.value)}
              options={[{ value: 'combine', label: t('Combine into one library') }, { value: 'separate', label: t('New folders become libraries of their own') }]} />
          </Row>
        </Section>
      )}
      {failed && !libraries ? <LoadFailed what={t('Your libraries')} why={why(failed)} retry={reload} />
        : !libraries ? <Spinner />
        : libraries.length === 0 ? <EmptyState title={t('No libraries yet')} text={t('Add one to tell the server where your media is.')} action={<Button onClick={() => setEditing(null)}>{t('Add your first library')}</Button>} />
        : (
          <>
            {libraries.map((l) => (
              <One key={l.id} library={l} sources={!!(settings.value?.values.specialsArchive || settings.value?.values.specialsCommons)} scan={scans.value?.get(l.id)} changed={() => { reload(); scans.reload() }} edit={() => setEditing(l)} forget={() => setForgetting(l)} />
            ))}
            <Section title={t('Every library')}>
              <Row label={t('Remove downloaded details')} desc={t('To try matching and downloading again from a clean start. What people watched, their lists and your own edits stay.')}>
                <Button size="sm" disabled={scanning} onClick={() => setForgetting(null)}>{t('Remove from every library…')}</Button>
              </Row>
            </Section>
          </>
        )}
      {editing !== undefined && (
        <Dialog title={editing ? t('Edit {name}', { name: editing.name }) : t('Add a library')} size="wide" className="set-modal" onClose={() => setEditing(undefined)}>
          <LibraryForm library={editing ?? undefined} join={libraries && { libraries, grouping }} onCancel={() => setEditing(undefined)}
            onSave={async (input, how) => {
              if (editing) {
                await askBeside(http, input.folders.filter((f) => !editing.folders?.includes(f)))
                const saved = await updateLibrary(http, editing.id, input)
                // Another folder is read at once; one taken away goes with the next scan too.
                if (String(saved.folders) !== String(editing.folders)) await startScan(http, saved.id, {}).catch((e) => toast(why(e), { tone: 'danger' }))
              } else if (how === 'combine' && input.folders.length) {
                await askBeside(http, input.folders)
                const into = await addLibraryFolders(http, { ...input, grouping: how })
                await startScan(http, into.id, {}).catch((e) => toast(why(e), { tone: 'danger' }))
              } else await addLibrary(http, input)
              setEditing(undefined)
              reload()
              scans.reload()
            }} />
        </Dialog>
      )}
      {forgetting !== undefined && libraries && (
        <Forget library={forgetting ?? undefined} libraries={libraries} close={() => setForgetting(undefined)} done={() => { reload(); scans.reload() }} />
      )}
    </>
  )
}

function One({ library: l, sources, scan, changed, edit, forget }: { library: Library; sources: boolean; scan?: ScanStatus; changed: () => void; edit: () => void; forget: () => void }) {
  const { http } = useSession()
  const switches = useReload(() => getLibrarySwitches(http, l.id))
  useChanges(['libraries'], switches.reload)
  const [busy, setBusy] = useState(false)
  // Until it is known, the actions a scan stops are held back.
  const scanning = scan?.scanning ?? true
  const folders = !!l.folders?.length
  const s = switches.value

  const press = async (mode?: ScanMode) => {
    setBusy(true)
    try { await (mode ? startScan(http, l.id, { mode }) : cancelScan(http, l.id)); changed() } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false) }
  }
  const flip = async (change: Partial<LibrarySwitches>, call: () => Promise<unknown>, done: string) => {
    if (s) switches.set({ ...s, ...change })
    try { await call(); toast(done); changed() } catch (e) { toast(why(e), { tone: 'danger' }) }
    switches.reload()
  }
  const checkArtwork = async () => {
    setBusy(true)
    try { await checkLibraryArtwork(http, l.id); toast(t('Checking the pictures. Tasks shows how it’s going.')); changed() } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false) }
  }
  const remove = async () => {
    if (!await ask({ title: t('Remove {name}?', { name: l.name }), body: t('Its files stay where they are.'), confirm: t('Remove'), danger: true })) return
    try { await deleteLibrary(http, l.id); changed(); toast(t('{name} removed', { name: l.name })) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  const purge = async () => {
    if (!await ask({
      title: t('Delete the metadata files in “{name}”?', { name: l.name }),
      body: t('Every .nfo and .metadata.json file in its folders is deleted, whoever wrote it, and the library is scanned again. Your media, pictures and subtitles stay. This can’t be undone.'),
      confirm: t('Delete metadata files'), danger: true,
    })) return
    try { const r = await purgeLibraryMetadata(http, l.id); toast(tn('{count} file deleted', '{count} files deleted', r.deleted)); changed() } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  const p = scan?.progress
  // What is done every now and then is in sight; the rest is one press away, so many libraries still fit a screen.
  const line = scan?.scanning ? (p ? p.phaseWords + (p.total ? ` · ${p.done}/${p.total}` : '') : t('Waiting to be scanned')) : scan?.result

  return (
    <Section title={l.name} desc={<>{kindName(l.kind)} · {tn('{count} title', '{count} titles', l.titles)}</>}>
      <Row label={t('Folders')} desc={<>{folders ? <Folders library={l} /> : t('None')}{folders && line && <span role="status" className="lib-line"><bdi>{line}</bdi></span>}</>}>
        {folders && (scan?.scanning
          ? <Button size="sm" busy={busy} onClick={() => void press()} aria-label={t('Stop scanning {name}', { name: l.name })}>{t('Stop')}</Button>
          : <Button size="sm" busy={busy} onClick={() => void press('changes')} aria-label={`${t('Scan for changes')}: ${l.name}`}>{t('Scan for changes')}</Button>)}
        <LinkButton size="sm" to={'/library/' + encodeURIComponent(l.id)} aria-label={t('Open {name}', { name: l.name })}>{t('Open')}</LinkButton>
        <Button size="sm" onClick={edit} aria-label={t('Edit {name}', { name: l.name })}>{t('Edit')}</Button>
      </Row>
      <details className="sf-more">
      <summary>{t('More')}<span className="sr-only"> · {l.name}</span></summary>
      {folders && (
        <Row label={t('Scan')} desc={t('A full scan reads every file and its details again.')}>
          <Button size="sm" disabled={busy || scan?.scanning} onClick={() => void press('full')} aria-label={t('Full scan of {name}', { name: l.name })}>{t('Full scan')}</Button>
        </Row>
      )}
      {folders && (
        <Row label={t('Pictures beside your files')} desc={t('Choose posters and backgrounds from the files beside each title again.')}>
          <Button size="sm" disabled={busy || scanning} onClick={() => void checkArtwork()} aria-label={`${t('Check pictures')}: ${l.name}`}>{t('Check pictures')}</Button>
        </Row>
      )}
      {s && l.kind === 'commercials' && (
        <Row label={t('Show in the menus and on Home')} desc={s.showMain ? t('It is shown in the menus, on Home and in searches, and still plays on channels.') : t('It is kept out of the menus, Home and searches. It still plays on channels.')}>
          <Switch label={t('Show {name} in the menus and on Home', { name: l.name })} checked={s.showMain}
            onChange={(show) => void flip({ showMain: show }, () => setLibraryMain(http, l.id, { show }), t('Saved'))} />
        </Row>
      )}
      {s && folders && NFO_KINDS.has(l.kind) && (
        <Row label={t('Use .nfo files from other programs')} desc={t('Changing this reads the library again in full.')}>
          <Switch label={t('Use .nfo files from other programs in {name}', { name: l.name })} checked={s.useNfo}
            onChange={(use) => void flip({ useNfo: use }, () => setLibraryNfo(http, l.id, { use }), t('Saved. {name} is being scanned.', { name: l.name }))} />
        </Row>
      )}
      {s && folders && l.kind !== 'radio' && (
        <Row label={t('Read-only')} desc={s.readOnly ? t('Nothing is written into these folders: no uploads, details, pictures or conversions.') : t('The server may save files here: uploads, and details and pictures beside the files when that is turned on.')}>
          <Switch label={t('Make {name} read-only', { name: l.name })} checked={s.readOnly}
            onChange={(readOnly) => void flip({ readOnly }, () => setLibraryReadOnly(http, l.id, { readOnly }), t('Saved'))} />
        </Row>
      )}
      {s && folders && (
        <Row label={t('Watch the folders')} desc={t('Changes are scanned as they happen. Off, the library is scanned every few hours, or when you ask.')}>
          <Switch label={t('Watch the folders of {name}', { name: l.name })} checked={s.watch}
            onChange={(watch) => void flip({ watch }, () => setLibraryWatch(http, l.id, { watch }), t('Saved'))} />
        </Row>
      )}
      {s && SPECIALS_KINDS.has(l.kind) && (
        <Row label={t('Get special features for new titles by itself')} desc={<>
          {t('The titles of newly added movies and series are sent to the sources you turned on. Only sure matches that are free to download are downloaded.')}
          {!sources && <span className="lib-line">{t('No place to search is turned on.')} <Link to="/settings/metadata">{t('Turn one on')}</Link></span>}
        </>}>
          <Switch label={t('Get special features for new titles of {name} by itself', { name: l.name })} checked={s.autoSpecials}
            disabled={!sources && !s.autoSpecials}
            onChange={(on) => void flip({ autoSpecials: on }, () => setLibraryAutoSpecials(http, l.id, { on }), t('Saved'))} />
        </Row>
      )}
      <Row label={t('Downloaded details')} desc={t('Take away what was downloaded, to match and download again.')}>
        <Button size="sm" disabled={scanning} onClick={forget} aria-label={t('Remove downloaded details of {name}', { name: l.name })}>{t('Remove…')}</Button>
        {folders && l.kind !== 'radio' && l.kind !== 'podcasts' && (
          <Button size="sm" variant="danger" disabled={scanning || !s || s.readOnly} onClick={() => void purge()} aria-label={t('Delete metadata files in {name}', { name: l.name })}>{t('Delete metadata files…')}</Button>
        )}
      </Row>
      <Row label={t('Remove this library')} desc={t('Its files stay where they are.')}>
        <Button size="sm" variant="danger" onClick={() => void remove()} aria-label={t('Remove {name}', { name: l.name })}>{t('Remove')}</Button>
      </Row>
      </details>
    </Section>
  )
}

function Forget({ library, libraries, close, done }: { library?: Library; libraries: Library[]; close: () => void; done: () => void }) {
  const { http } = useSession()
  const [what, setWhat] = useState<Required<ForgetRequest>>({ files: true, details: true, rescan: false })
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState('')
  const set = (change: Partial<ForgetRequest>) => setWhat((w) => ({ ...w, ...change }))
  const go = async () => {
    setBusy(true); setFailure('')
    try {
      // One at a time: each may rewrite a folder's worth of files.
      for (const l of library ? [library] : libraries) await forgetLibraryMetadata(http, l.id, what)
      toast(t('Downloaded details removed'))
      done(); close()
    } catch (e) { setFailure(why(e)); setBusy(false); done() }
  }
  return (
    <Dialog title={library ? t('Remove downloaded details from {name}?', { name: library.name }) : t('Remove downloaded details from every library?')} onClose={close}
      actions={<><Button variant="ghost" onClick={close}>{t('Cancel')}</Button><Button variant="danger" busy={busy} disabled={!what.files && !what.details} onClick={() => void go()}>{t('Remove')}</Button></>}>
      <Tick checked={what.details} onChange={(details) => set({ details })} title={t('Put the details back to what the file names say')} />
      <Tick checked={what.files} onChange={(files) => set({ files })} title={t('Delete what the server saved beside the media')} />
      <Tick checked={what.rescan} onChange={(rescan) => set({ rescan })} title={t('Scan again afterward')} />
      {failure && <div className="error" role="alert">{failure}</div>}
    </Dialog>
  )
}
