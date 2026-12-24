// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The pages and the menu everyone is sent: put a page's sections or the menu's entries in order or take some out, change
// a section or add one, try it as a draft, preview and check it, publish it, go back to an earlier version or to the built-in one, and carry it all to another server.
import { useRef, useState } from 'react'
import { Link, useLocation } from 'react-router-dom'
import { date, t } from '../../i18n'
import { IconLeft } from '../../icons'
import { ArrangeList } from '../../sdui/ArrangeList'
import { Button } from '../../ui/Button'
import { Switch } from '../../ui/Field'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import {
  checkScreens, dropScreenDraft, exportScreensPath, getStoredScreen, importScreens, listScreenVersions, listStoredScreens, publishScreenDraft,
  resetStoredScreen, rollBackScreen, saveStoredScreen, type ScreenBundle, type ScreenIssue, type StoredScreen, type StoredScreenHead,
} from '../api/client.generated'
import { BASE } from '../api/http'
import { useChanges } from '../events'
import { useReload } from '../forms'
import { saveFile } from '../screens/files'
import { useSession } from '../session'
import { LoadFailed, NotFound, PageHead, Row, SaveBar, Section, Spinner } from '../ui/parts'
import { why } from '../words'
import { arranged, entriesOf, entryKind, entryName, withItem, withSection, type Doc, type Entry } from './pageDoc'
import { pageName } from './pageNames'
import { AddSection, Changes, MenuEntryDialog, Presets, Preview, SectionDialog } from './PageTools'
import { useLeaveGuard } from './form'

const BASE_PATH = '/settings/pages'
const from = (s: StoredScreenHead) => (s.source === 'custom' ? t('Your own') : s.source === 'replaced' ? t('Changed here') : t('Built in'))

export function PagesAndMenu() {
  const below = useLocation().pathname.split('/').filter(Boolean).slice(2)
  if (below.length > 1) return <NotFound />
  return below[0] ? <One key={below[0]} id={decodeURIComponent(below[0])} /> : <All />
}

function All() {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => listStoredScreens(http))
  useChanges(['server'], reload)
  const file = useRef<HTMLInputElement>(null)
  const [busy, setBusy] = useState(false)

  // An import is kept as drafts: nobody is shown anything until each page is published.
  const load = async (f: File | undefined) => {
    if (!f) return
    setBusy(true)
    try {
      const data = JSON.parse(await f.text()) as ScreenBundle
      const { kept } = await importScreens(http, { sdui: data.sdui, pages: data.pages ?? [], menu: data.menu, publish: false })
      toast(t('{n} kept as drafts. Open each one to publish it.', { n: kept }))
      reload()
    } catch (e) {
      toast(e instanceof SyntaxError ? t('That file isn’t an export of pages.') : why(e), { tone: 'danger' })
    } finally {
      setBusy(false)
      if (file.current) file.current.value = ''
    }
  }

  return (
    <>
      <PageHead title={t('Pages and menu')} desc={t('What every app shows everyone: the menu, and the sections of each page. Each person can still arrange their own on top.')}
        actions={<>
          <Button onClick={() => saveFile(BASE + exportScreensPath(), 'pages.json')}>{t('Export')}</Button>
          <Button busy={busy} onClick={() => file.current?.click()}>{t('Import…')}</Button>
          <input ref={file} type="file" accept=".json,application/json" hidden onChange={(e) => void load(e.target.files?.[0])} />
        </>} />
      {!value ? (failed ? <LoadFailed what={t('Pages and menu')} why={why(failed)} retry={reload} /> : <Spinner />) : (
        <Section>
          {value.screens.map((s) => ({ ...s, name: pageName(s.page, s.title) }))
            .sort((a, b) => Number(b.page === 'menu') - Number(a.page === 'menu') || a.name.localeCompare(b.name)).map((s) => (
            <Row key={s.page} label={<Link to={BASE_PATH + '/' + encodeURIComponent(s.page)}><bdi>{s.name}</bdi></Link>} desc={from(s)}>
              {s.draft !== undefined && <span className="set-pill warn">{t('Draft')}</span>}
            </Row>
          ))}
        </Section>
      )}
    </>
  )
}

const back = () => <Link to={BASE_PATH} className="back-link"><IconLeft size={18} /><span>{t('Pages and menu')}</span></Link>

function One({ id }: { id: string }) {
  const { http } = useSession()
  const { value, failed, reload } = useReload(async () => {
    const [screen, list] = await Promise.all([getStoredScreen(http, id), listStoredScreens(http)])
    return { screen, head: list.screens.find((s) => s.page === id) }
  })
  if (!value) return <>{back()}{failed ? <LoadFailed what={t('This page')} why={why(failed)} retry={reload} /> : <Spinner />}</>
  const { screen, head } = value
  const title = pageName(id, head?.title)
  // Read again from the start after every change, so the list shows what is saved.
  return <>{back()}<Editor key={screen.revision + '/' + (screen.draft ?? '')} id={id} title={title} screen={screen} head={head} reload={reload} /></>
}

function Editor({ id, title, screen, head, reload }: { id: string; title: string; screen: StoredScreen; head?: StoredScreenHead; reload: () => void }) {
  const { http } = useSession()
  const [asSaved] = useState<Doc>(() => screen.draftDocument ?? screen.inUse ?? {})
  // The page as it is being changed: sections edited and added. Order and what is left out are kept beside it.
  const [doc, setDoc] = useState(asSaved)
  const kind = head?.kind ?? ''
  const [editing, setEditing] = useState<Entry | null>(null)
  const [open, setOpen] = useState<'' | 'add' | 'entry' | 'presets' | 'preview' | 'changes'>('')
  const [found, setFound] = useState<ScreenIssue[] | null>(null)
  const entries = entriesOf(doc, id)
  const saved = entriesOf(asSaved, id).map((e) => e.id)
  const [order, setOrder] = useState(saved)
  const [out, setOut] = useState<Set<string>>(new Set())
  const [busy, setBusy] = useState('')
  const dirty = doc !== asSaved || out.size > 0 || order.some((x, i) => x !== saved[i])
  useLeaveGuard(dirty)
  const by = new Map(entries.map((e) => [e.id, e]))

  const act = async (what: string, call: () => Promise<unknown>, done: string) => {
    setBusy(what)
    try { await call(); toast(done); reload() } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy('') }
  }
  const save = (publish: boolean) => act(publish ? 'publish' : 'draft', () => saveStoredScreen(http, id, { document: arranged(doc, id, order, out), publish, revision: screen.revision }),
    publish ? t('Published') : t('Kept as a draft'))
  const publishDraft = async () => {
    setBusy('publish')
    try { await publishScreenDraft(http, id); toast(t('Published')); reload() } catch (e) {
      // Published again since the draft was begun: theirs is only replaced when this person says so.
      if ((e as { status?: number }).status === 409 && await ask({ title: t('Replace the newer version?'), body: t('This page was published again after your draft was begun.'), confirm: t('Publish the draft'), danger: true })) {
        await act('publish', () => publishScreenDraft(http, id, { overwrite: true }), t('Published'))
      } else toast(why(e), { tone: 'danger' })
    } finally { setBusy('') }
  }
  const reset = async () => {
    if (await ask({ title: t('Show everyone the built-in one again?'), body: t('Your versions stay in the history.'), confirm: t('Use the built-in one'), danger: true }))
      await act('reset', () => resetStoredScreen(http, id), t('The built-in one is shown again'))
  }
  const issues = screen.draftDocument ? screen.draftIssues : screen.issues
  const keep = (section: Entry) => {
    setDoc((was) => (id === 'menu' ? withItem(was, section) : withSection(was, section)))
    setOrder((was) => (was.includes(section.id) ? was : [...was, section.id]))
    setEditing(null); setFound(null)
  }
  const check = async () => {
    setBusy('check'); setFound(null)
    const now = arranged(doc, id, order, out)
    try { setFound((await checkScreens(http, id === 'menu' ? { menu: now } : { pages: [now] })).issues) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy('') }
  }

  return (
    <>
      <PageHead title={title} desc={screen.draftDocument ? t('You are looking at the draft. Nobody else sees it until you publish it.') : t('This is what everyone is shown.')} />
      {issues.length > 0 && <ul className="srv-list" role="status">{issues.map((x, i) => <li key={i} className={'set-note ' + (x.severity === 'error' ? 'bad' : '')}>{x.message}</li>)}</ul>}
      <Section title={id === 'menu' ? t('Entries') : t('Sections')} desc={t('Turn one off to take it out. The built-in one and the history bring it back.')}>
        {entries.length === 0 ? <p className="muted">{t('Nothing to arrange.')}</p> : (
          <ArrangeList label={title} canMove canHide
            rows={order.map((x) => ({ id: x, title: entryName(by.get(x)!), note: entryKind(by.get(x)!), hidden: out.has(x) }))}
            extra={(row) => <Button size="sm" aria-label={t('Edit {name}', { name: row.title })} onClick={() => setEditing(by.get(row.id)!)}>{t('Edit')}</Button>}
            onMove={(x, to) => setOrder((was) => { const next = was.filter((y) => y !== x); next.splice(to, 0, x); return next })}
            onHidden={(x, hidden) => setOut((was) => { const next = new Set(was); if (hidden) next.add(x); else next.delete(x); return next })} />
        )}
        {id === 'menu' && <p className="app-actions"><Button onClick={() => setOpen('entry')}>{t('Add an entry…')}</Button></p>}
        {id !== 'menu' && <p className="app-actions">
          <Button onClick={() => setOpen('add')}>{t('Add a section…')}</Button>
          <Button disabled={dirty} onClick={() => setOpen('presets')}>{t('Ready-made…')}</Button>
        </p>}
        <p className="app-actions">
          <Button busy={busy === 'check'} onClick={() => void check()}>{t('Check')}</Button>
          <Button disabled={dirty} onClick={() => setOpen('preview')}>{t('Preview')}</Button>
          {id !== 'menu' && screen.draft !== undefined && <Button disabled={dirty} onClick={() => setOpen('changes')}>{t('What changes')}</Button>}
        </p>
        {dirty && <p className="muted">{t('Keep your changes as a draft to preview them or use something ready-made.')}</p>}
        {found && (found.length === 0 ? <p role="status">{t('Nothing is wrong.')}</p>
          : <ul className="srv-list" role="status">{found.map((x, i) => <li key={i} className={'set-note ' + (x.severity === 'error' ? 'bad' : '')}>{x.message} <bdi className="muted">{x.path}</bdi></li>)}</ul>)}
      </Section>
      {editing && id !== 'menu' && <SectionDialog section={editing} doc={doc} kind={kind} done={keep} close={() => setEditing(null)} />}
      {editing && id === 'menu' && <MenuEntryDialog entry={editing} doc={doc} done={keep} close={() => setEditing(null)} />}
      {open === 'entry' && <MenuEntryDialog doc={doc} done={(e) => { setOpen(''); keep(e) }} close={() => setOpen('')} />}
      {open === 'add' && <AddSection doc={doc} kind={kind} add={(s) => { setOpen(''); setEditing(s) }} close={() => setOpen('')} />}
      {open === 'presets' && <Presets page={id} kind={kind} applied={() => { setOpen(''); reload() }} close={() => setOpen('')} />}
      {open === 'preview' && <Preview page={id} close={() => setOpen('')} />}
      {open === 'changes' && <Changes page={id} close={() => setOpen('')} />}
      {dirty && <p className="app-actions"><Button busy={busy === 'draft'} onClick={() => void save(false)}>{t('Keep as a draft')}</Button></p>}
      <SaveBar dirty={dirty} busy={busy === 'publish'} save={() => void save(true)} discard={() => { setDoc(asSaved); setOrder(saved); setOut(new Set()); setFound(null) }} />
      <Section title={t('Versions')}>
        {!dirty && screen.draft !== undefined && (
          <Row label={t('Draft')} desc={t('Waiting to be published.')}>
            <Button variant="primary" size="sm" busy={busy === 'publish'} onClick={() => void publishDraft()}>{t('Publish')}</Button>
            <Button size="sm" busy={busy === 'drop'} onClick={() => void act('drop', () => dropScreenDraft(http, id), t('The draft is gone'))}>{t('Throw it away')}</Button>
          </Row>
        )}
        {head && head.source !== 'builtin' && screen.builtIn && (
          <Row label={t('Built-in version')} desc={t('As the server came with it.')}><Button size="sm" busy={busy === 'reset'} onClick={() => void reset()}>{t('Use the built-in one')}</Button></Row>
        )}
        <History id={id} busy={busy} restore={(v) => void act('back' + v, () => rollBackScreen(http, id, String(v)), t('Version {n} is shown to everyone again', { n: v }))} />
      </Section>
    </>
  )
}

function History({ id, busy, restore }: { id: string; busy: string; restore: (version: number) => void }) {
  const { http } = useSession()
  const [open, setOpen] = useState(false)
  return (
    <>
      <Row label={t('Earlier versions')}><Switch label={t('Show earlier versions')} checked={open} onChange={setOpen} /></Row>
      {open && <Versions http={http} id={id} busy={busy} restore={restore} />}
    </>
  )
}

function Versions({ http, id, busy, restore }: { http: ReturnType<typeof useSession>['http']; id: string; busy: string; restore: (version: number) => void }) {
  const { value, failed, reload } = useReload(() => listScreenVersions(http, id))
  if (!value) return failed ? <LoadFailed what={t('Earlier versions')} why={why(failed)} retry={reload} /> : <Spinner />
  if (!value.versions.length) return <p className="muted">{t('Nothing has been saved yet.')}</p>
  return value.versions.map((v) => (
    <Row key={v.version} label={<>{t('Version {n}', { n: v.version })}{v.published && <span className="set-pill live">{t('In use')}</span>}{v.draft && <span className="set-pill warn">{t('Draft')}</span>}</>}
      desc={<>{date(v.savedAt * 1000, { dateStyle: 'medium', timeStyle: 'short' })} · <bdi>{v.savedBy}</bdi>{v.note && <> · <bdi>{v.note}</bdi></>}</>}>
      {!v.published && !v.draft && <Button size="sm" busy={busy === 'back' + v.version} aria-label={t('Use version {version}', { version: v.version })} onClick={() => restore(v.version)}>{t('Use this version')}</Button>}
    </Row>
  ))
}
