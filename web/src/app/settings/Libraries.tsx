// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The libraries: what each is called, what it holds, the folders it comes from, how it is read, and clearing out what
// was downloaded for it.
import { useEffect, useState } from 'react'
import { Link, useSearchParams } from 'react-router-dom'
import { t, tn } from '../../i18n'
import { IconMore, IconPlus } from '../../icons'
import { Button, IconButton, LinkButton } from '../../ui/Button'
import { Switch } from '../../ui/Field'
import { Menu } from '../../ui/Menu'
import { Dialog, ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import {
  browseTitles, cancelScan, deleteLibrary, forgetLibraryMetadata, getLibrarySwitches, getPicturePath, getScan, getSettings,
  checkLibraryArtwork, listLibraries, purgeLibraryMetadata, setLibraryAutoSpecials, setLibraryMain, setLibraryNfo, setLibraryReadOnly, setLibraryWatch, startScan, updateLibrary,
  type ForgetRequest, type Library, type LibrarySwitches, type ScanMode, type ScanStatus,
} from '../api/client.generated'
import { AddLibrary, kindIcon } from '../AddLibrary'
import { BASE } from '../api/http'
import { useChanges } from '../events'
import { useReload } from '../forms'
import { Folders, LibraryForm } from '../libraries'
import { kindName } from '../roles'
import { askBeside } from '../beside'
import { useSession } from '../session'
import { LoadFailed, PageHead, Row, Section, Spinner, Tick } from '../ui/parts'
import { EmptyState } from '../../ui/EmptyState'
import { why } from '../words'
import { useHashTarget } from './form'
import { readModuleMenus, type ModuleMenu } from './moduleMenus'
import { useModuleRun } from './moduleRun'
import './libraries.css'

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
  // Adding is a page of its own; a link may ask for it straight away.
  const [search, setSearch] = useSearchParams()
  const adding = search.has('add')
  const setAdding = (on: boolean) => setSearch(on ? { add: '' } : {}, { replace: !on })
  const [editing, setEditing] = useState<Library | null>(null)
  const [options, setOptions] = useState('')
  // Whose downloaded details are being removed: one library, or null for every one.
  const [forgetting, setForgetting] = useState<Library | null | undefined>(undefined)
  useHashTarget(!!libraries && !!settings.value)
  const changed = () => { reload(); scans.reload() }

  if (adding) {
    return (
      <>
        <PageHead title={t('Add a library')} />
        {!libraries ? <Spinner /> : <AddLibrary libraries={libraries} onMade={changed} onCancel={() => setAdding(false)} onDone={() => setAdding(false)} />}
      </>
    )
  }

  return (
    <>
      <PageHead title={t('Libraries')} desc={t('What this server holds: each library has a name, a kind, and the folders on the server’s computer that it comes from.')}
        actions={extra.value?.length
          ? <Menu label={t('Add')} items={[{ key: 'library', label: t('Add a library'), onSelect: () => setAdding(true) }, ...extra.value.map((m) => ({ key: m.module + '.' + m.id, label: m.label, onSelect: () => void module.run(m) }))]}
              trigger={(p) => <Button {...p} variant="primary" busy={module.busy} icon={<IconPlus />}>{t('Add…')}</Button>} />
          : <Button variant="primary" icon={<IconPlus />} onClick={() => setAdding(true)}>{t('Add a library')}</Button>} />
      {module.dialog}
      {failed && !libraries ? <LoadFailed what={t('Your libraries')} why={why(failed)} retry={reload} />
        : !libraries ? <Spinner />
        : libraries.length === 0 ? <EmptyState title={t('No libraries yet')} text={t('Add one to tell the server where your media is.')} action={<Button onClick={() => setAdding(true)}>{t('Add your first library')}</Button>} />
        : (
          <>
            <ul className="lc-grid">
              {libraries.map((l) => (
                <One key={l.id} library={l} sources={!!(settings.value?.values.specialsArchive || settings.value?.values.specialsCommons)} scan={scans.value?.get(l.id)} changed={changed}
                  edit={() => setEditing(l)} forget={() => setForgetting(l)} open={options === l.id} setOpen={(on) => setOptions(on ? l.id : '')} />
              ))}
            </ul>
            <Section title={t('Every library')}>
              <Row label={t('Remove downloaded details')} desc={t('To try matching and downloading again from a clean start. What people watched, their lists and your own edits stay.')}>
                <Button size="sm" disabled={scanning} onClick={() => setForgetting(null)}>{t('Remove from every library…')}</Button>
              </Row>
            </Section>
          </>
        )}
      {editing && (
        <Dialog title={t('Edit {name}', { name: editing.name })} size="wide" className="set-modal" onClose={() => setEditing(null)}>
          <LibraryForm library={editing} onCancel={() => setEditing(null)}
            onSave={async (input) => {
              await askBeside(http, input.folders.filter((f) => !editing.folders?.includes(f)))
              const saved = await updateLibrary(http, editing.id, input)
              // Another folder is read at once; one taken away goes with the next scan too.
              if (String(saved.folders) !== String(editing.folders)) await startScan(http, saved.id, {}).catch((e) => toast(why(e), { tone: 'danger' }))
              setEditing(null)
              changed()
            }} />
        </Dialog>
      )}
      {forgetting !== undefined && libraries && (
        <Forget library={forgetting ?? undefined} libraries={libraries} close={() => setForgetting(undefined)} done={changed} />
      )}
    </>
  )
}

/** Up to four posters of what the library holds, or its kind's picture while it holds none. */
function Art({ library }: { library: Library }) {
  const { http } = useSession()
  const { value, reload } = useReload(() => browseTitles(http, { library: library.id, limit: 4 }).then((p) => p.items.map((i) => i.pictures?.poster).filter((x) => !!x), () => [] as string[]))
  useChanges(['libraries'], reload)
  return value?.length
    ? <div className="lc-art">{value.map((p) => <img key={p} src={BASE + getPicturePath(p!, { w: 200 })} alt="" loading="lazy" />)}</div>
    : <div className="lc-art none">{kindIcon(library.kind)}</div>
}

function One({ library: l, sources, scan, changed, edit, forget, open, setOpen }: { library: Library; sources: boolean; scan?: ScanStatus; changed: () => void; edit: () => void; forget: () => void; open: boolean; setOpen: (on: boolean) => void }) {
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
  const line = scan?.scanning ? (p ? p.phaseWords + (p.total ? ` · ${p.done}/${p.total}` : '') : t('Waiting to be scanned')) : scan?.result
  const radio = l.kind === 'radio'
  const items = [
    ...(folders ? [
      scan?.scanning ? { key: 'stop', label: t('Stop scanning'), disabled: busy, onSelect: () => void press() } : { key: 'changes', label: t('Scan for changes'), disabled: busy, onSelect: () => void press('changes') },
      { key: 'full', label: t('Full scan'), disabled: busy || scan?.scanning, onSelect: () => void press('full') },
      { key: 'art', label: t('Check pictures'), disabled: busy || scanning, onSelect: () => void checkArtwork() },
    ] : []),
    { key: 'edit', label: t('Name and folders…'), onSelect: edit },
    { key: 'options', label: t('More choices…'), onSelect: () => setOpen(true) },
    { kind: 'separator' as const, key: 'sep' },
    { key: 'forget', label: t('Remove downloaded details…'), disabled: scanning, onSelect: forget },
    ...(folders && !radio && l.kind !== 'podcasts' ? [{ key: 'purge', label: t('Delete metadata files…'), danger: true, disabled: scanning || !s || s.readOnly, onSelect: () => void purge() }] : []),
    { key: 'remove', label: t('Remove this library…'), danger: true, onSelect: () => void remove() },
  ]

  return (
    <li className="lc">
      <Art library={l} />
      <h2><bdi>{l.name}</bdi></h2>
      <p className="muted">{kindName(l.kind)} · {tn('{count} title', '{count} titles', l.titles)}</p>
      <p className="lc-line" role="status"><bdi>{folders ? line : ''}</bdi></p>
      <Folders library={l} />
      <div className="lc-actions">
        <LinkButton variant="primary" to={'/library/' + encodeURIComponent(l.id)} aria-label={t('Open {name}', { name: l.name })}>{t('Open')}</LinkButton>
        <Menu label={t('More for {name}', { name: l.name })} items={items} trigger={(props) => <IconButton {...props} label={t('More for {name}', { name: l.name })}><IconMore /></IconButton>} />
      </div>
      {open && (
        <Dialog title={t('Choices for {name}', { name: l.name })} size="wide" className="set-modal" onClose={() => setOpen(false)}>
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
        <Row label={t('Read-only')} desc={s.readOnly ? t('Nothing is written into these folders: no uploads, details, pictures or conversions.') : t('Off: the server may save uploads, details and pictures beside the files here.')}>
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
        </Dialog>
      )}
    </li>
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
