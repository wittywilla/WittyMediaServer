// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Which disc: one of the libraries' discs, or a disc folder or image found by looking through the server's files. Any
// page that wants a disc uses this, so that it is picked the same way everywhere.

import { lazy, Suspense, useState } from 'react'
import { t, tn } from '../../i18n'
import { IconDisc, IconExpand, IconFolder } from '../../icons'
import { Button } from '../../ui/Button'
import { Input, Switch } from '../../ui/Field'
import { Tabs } from '../../ui/Choice'
import { toast } from '../../ui/Toast'
import { getPicturePath, listLibraries, pickFolder, type DiagnoserDisc } from '../api/client.generated'
import { BASE } from '../api/http'
import { useReload } from '../forms'
import { useSession } from '../session'
import { why } from '../words'
import { ServerBrowser, useBrowser } from './Browse'
import { lastName } from './model'
import { filesLevel } from './platform'
import './discpicker.css'

const FileSelector = lazy(() => import('./FileManager').then((m) => ({ default: m.FileSelector })))

export type PickedDisc = { path: string; title: string; kind: string; item?: string }

export const discKind = (kind: string) => (kind === 'dvd' ? t('DVD') : kind === 'bluray' ? t('Blu-ray') : kind === 'cd' ? t('CD') : t('Disc image'))

/** The title's poster, where it has one. */
export function DiscArt({ item }: { item?: string }) {
  const [none, setNone] = useState('')
  return item && none !== item
    ? <img className="dp-art" src={BASE + getPicturePath(item + '-poster', { w: 240 })} alt="" loading="lazy" onError={() => setNone(item)} />
    : <span className="dp-art none"><IconDisc size={40} /></span>
}

export function DiscPicker({ discs, onPick }: { discs: DiagnoserDisc[]; onPick: (disc: PickedDisc) => void }) {
  const { http } = useSession()
  const [tab, setTab] = useState(discs.length ? 'library' : 'files')
  const [find, setFind] = useState('')
  const [folders, setFolders] = useState(false)
  const [start, setStart] = useState('')
  const [windowed, setWindowed] = useState(false)
  const [wide, setWide] = useState(false)
  const browser = useBrowser()
  const shown = discs.filter((d) => (d.title + ' ' + d.library).toLocaleLowerCase().includes(find.trim().toLocaleLowerCase()))
  const names = [...new Set(shown.map((d) => d.libraryId))]

  // The system's own window, only for someone at the server's computer.
  const atTheServer = /^(localhost|127(\.\d+){3}|\[::1\])$/.test(location.hostname)
  const inWindow = async () => {
    setWindowed(true)
    try {
      const { path } = await pickFolder(http)
      if (path) onPick({ path, title: lastName(path), kind: '' })
    } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setWindowed(false) }
  }
  const browse = (path: string) => { setStart(path); setTab('files') }

  return (
    <div className="dp">
      {discs.length > 0 && <Tabs value={tab} look="seg" className="dp-ways" label={t('Where to find the disc')} panelId="dp-panel" onChange={setTab} items={[{ value: 'library', label: t('From a library') }, { value: 'files', label: t('Browse for a file') }]} />}
      <div id="dp-panel" role={discs.length ? 'tabpanel' : undefined}>
        {tab === 'library' ? (
          <>
            <div className="dp-tools">
              <Input aria-label={t('Search the discs')} placeholder={t('Search the discs')} value={find} onChange={(e) => setFind(e.target.value)} />
              <span className="dp-switch">{t('Show folders')}<Switch label={t('Show folders')} checked={folders} onChange={setFolders} /></span>
            </div>
            {!shown.length && <p className="muted">{t('No disc has that name.')}</p>}
            {names.map((library) => {
              const of = shown.filter((d) => d.libraryId === library)
              return (
                <section key={library}>
                  <div className="dp-head">
                    <h3><bdi>{of[0].library}</bdi> <span className="muted">{tn('{count} disc', '{count} discs', of.length)}</span></h3>
                    {folders && <FolderButton library={library} onOpen={browse} />}
                  </div>
                  <ul className="dp-grid">
                    {of.map((d) => (
                      <li key={d.itemId}>
                        <button type="button" onClick={() => onPick({ path: d.path, title: d.title, kind: d.kind, item: d.itemId })}>
                          <DiscArt item={d.itemId} />
                          <b><bdi>{d.title}</bdi></b>
                          <span className="muted">{discKind(d.kind)}</span>
                          {folders && <small className="muted"><bdi>{d.path}</bdi></small>}
                        </button>
                      </li>
                    ))}
                  </ul>
                </section>
              )
            })}
          </>
        ) : (
          <>
            <ServerBrowser key={start} start={start || undefined} discs onDisc={(path, name) => onPick({ path, title: name, kind: '' })} newFolders={false} />
            {browser && filesLevel() !== 'none' && <Button variant="ghost" icon={<IconExpand />} onClick={() => setWide(true)}>{t('Browse in a full window')}</Button>}
            {wide && <Suspense fallback={null}><FileSelector what="disc" onClose={() => setWide(false)} onPick={(path, title) => { setWide(false); onPick({ path, title, kind: '' }) }} /></Suspense>}
            {atTheServer && <Button variant="ghost" icon={<IconFolder />} busy={windowed} onClick={() => void inWindow()}>{windowed ? t('Waiting for the folder window…') : t('Open this computer’s folder window')}</Button>}
          </>
        )}
      </div>
    </div>
  )
}

/** Goes through a library's own folders in the file browser. */
function FolderButton({ library, onOpen }: { library: string; onOpen: (path: string) => void }) {
  const { http } = useSession()
  const { value } = useReload(() => listLibraries(http))
  const folder = value?.libraries.find((l) => l.id === library)?.folders?.[0]
  if (!folder) return null
  return <Button size="sm" onClick={() => onOpen(folder)}>{t('Go through its folders')}</Button>
}
