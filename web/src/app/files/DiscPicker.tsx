// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Which disc: one of the libraries' discs, or a disc folder or image found by looking through the server's files. Any
// page that wants a disc uses this, so that it is picked the same way everywhere.

import { useState } from 'react'
import { t, tn } from '../../i18n'
import { IconDisc, IconFolder } from '../../icons'
import { Button } from '../../ui/Button'
import { Input, Switch } from '../../ui/Field'
import { Tabs } from '../../ui/Choice'
import { toast } from '../../ui/Toast'
import { browseTitles, getPicturePath, listLibraries, pickFolder, type DiagnoserDisc } from '../api/client.generated'
import { BASE } from '../api/http'
import { useReload } from '../forms'
import { useSession } from '../session'
import { why } from '../words'
import { FileBrowser } from './FileBrowser'
import './discpicker.css'

export type PickedDisc = { path: string; title: string; kind: string; picture?: string }

export const discKind = (kind: string) => (kind === 'dvd' ? t('DVD') : kind === 'bluray' ? t('Blu-ray') : kind === 'cd' ? t('CD') : t('Disc image'))

/** The poster of each title of these libraries that is on a disc, where there is one. */
export function usePosters(discs: DiagnoserDisc[]) {
  const { http } = useSession()
  const libraries = [...new Set(discs.map((d) => d.libraryId))].join()
  const { value } = useReload(async () => {
    const found = new Map<string, string>()
    await Promise.all(libraries.split(',').filter(Boolean).map((library) => browseTitles(http, { library, limit: 200 }).then((p) => {
      for (const item of p.items) if (item.pictures?.poster) found.set(item.id, item.pictures.poster)
    }, () => undefined)))
    return found
  })
  return value ?? new Map<string, string>()
}

export function DiscArt({ picture }: { picture?: string }) {
  return picture ? <img className="dp-art" src={BASE + getPicturePath(picture, { w: 240 })} alt="" loading="lazy" /> : <span className="dp-art none"><IconDisc size={40} /></span>
}

export function DiscPicker({ discs, onPick }: { discs: DiagnoserDisc[]; onPick: (disc: PickedDisc) => void }) {
  const { http } = useSession()
  const posters = usePosters(discs)
  const [tab, setTab] = useState(discs.length ? 'library' : 'files')
  const [find, setFind] = useState('')
  const [folders, setFolders] = useState(false)
  const [start, setStart] = useState('')
  const [windowed, setWindowed] = useState(false)
  const shown = discs.filter((d) => (d.title + ' ' + d.library).toLocaleLowerCase().includes(find.trim().toLocaleLowerCase()))
  const names = [...new Set(shown.map((d) => d.libraryId))]

  // The system's own window, only for someone at the server's computer.
  const atTheServer = /^(localhost|127(\.\d+){3}|\[::1\])$/.test(location.hostname)
  const inWindow = async () => {
    setWindowed(true)
    try {
      const { path } = await pickFolder(http)
      if (path) onPick({ path, title: path.split(/[\\/]/).filter(Boolean).at(-1) ?? path, kind: '' })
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
                        <button type="button" onClick={() => onPick({ path: d.path, title: d.title, kind: d.kind, picture: posters.get(d.itemId) })}>
                          <DiscArt picture={posters.get(d.itemId)} />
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
            <p className="muted">{t('Only folders and disc images are shown.')}</p>
            <FileBrowser key={start} start={start || undefined} discs onDisc={(path, name) => onPick({ path, title: name, kind: '' })} newFolders={false} />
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
