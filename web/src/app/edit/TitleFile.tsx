// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// One editor for what a title's .wittyinfo (a song's: .wittyaudio) says, its parts at the side. Each part keeps its
// draft and saves with its own Save. Where the title already has a way to change something, the part leads there.

import { lazy, Suspense, useRef, useState, type ReactNode } from 'react'
import { t } from '../../i18n'
import { useSession } from '../session'
import { Button } from '../../ui/Button'
import { Dialog } from '../../ui/Overlay'
import { getWittyinfo } from '../api/client.generated'
import type { Http } from '../api/http'
import { useReload } from '../forms'
import { BASE } from '../api/http'
import { Spinner } from '../ui/parts'
import { AdminOnly, useTitleTarget, Waiting, type TitleProps } from './common'
import { InEditor } from './Frame'
import { isHomeVideo } from './rules'
import { FilePart } from './FilePart'
import './edit.css'

const EditDetails = lazy(() => import('./EditDetails').then((m) => ({ default: m.EditDetails })))
const ArtworkPicker = lazy(() => import('./ArtworkPicker').then((m) => ({ default: m.ArtworkPicker })))
const Scenes = lazy(() => import('./MarkersEditor').then((m) => ({ default: m.MarkersEditor })))
const Subtitles = lazy(() => import('./Subtitles').then((m) => ({ default: m.SubtitlesDialog })))
const Languages = lazy(() => import('./Translations').then((m) => ({ default: m.TranslationsDialog })))
const MusicEdit = lazy(() => import('./MusicEdit').then((m) => ({ default: m.MusicEdit })))
const Lyrics = lazy(() => import('../music/LyricTiming').then((m) => ({ default: m.LyricTiming })))

type Part = { id: string; label: string; body: () => ReactNode }

function Editor({ heading, name, parts, close }: { heading: string; name: string; parts: Part[]; close: () => void }) {
  const [at, setAt] = useState(parts[0].id)
  // The open part's own way of closing: it asks first when something would be lost.
  const leave = useRef<(() => void) | null>(null)
  const part = parts.find((p) => p.id === at) ?? parts[0]
  return (
    <Dialog title={heading} description={<bdi>{name}</bdi>} size="wide" className="tf" onClose={() => (leave.current ?? close)()}>
      <div className="tf-layout">
        <nav className="tf-parts" aria-label={t('Parts of the editor')}>
          {parts.map((p) => <Button key={p.id} variant={p.id === part.id ? 'primary' : 'ghost'} aria-current={p.id === part.id ? 'page' : undefined} onClick={(e) => { setAt(p.id); e.currentTarget.scrollIntoView({ block: 'nearest', inline: 'nearest' }) }}>{p.label}</Button>)}
        </nav>
        <section className="tf-part" aria-label={part.label} key={part.id}>
          <InEditor.Provider value={leave}><Suspense fallback={<Spinner />}>{part.body()}</Suspense></InEditor.Provider>
        </section>
      </div>
    </Dialog>
  )
}

/** The details or pictures the file holds, and the way to the title's own place for changing them. */
function Lead({ target, id, what, open }: { target: 'item' | 'show'; id: string; what: 'details' | 'pictures'; open: () => void }) {
  const { http } = useSession()
  const file = useReload(() => getWittyinfo(http, target, id))
  const info = (file.value?.info ?? {}) as { details?: Record<string, unknown> }
  const said = Object.entries(info.details ?? {}).filter((e): e is [string, string] => typeof e[1] === 'string' && !!e[1])
  const pictures = (file.value?.files ?? []).filter((f) => f.url)
  return (
    <div className="te-stack">
      <p>{what === 'details' ? t('Title, summary, people and the rest are changed in the title’s own details.') : t('The poster, backdrop and other pictures are chosen in the title’s artwork.')}</p>
      <div><Button variant="primary" onClick={open}>{what === 'details' ? t('Edit details') : t('Artwork')}</Button></div>
      {what === 'details' && said.length > 0 && <>
        <h3>{t('Said by the title’s file')}</h3>
        <dl className="tf-said">{said.map(([k, v]) => <div key={k}><dt>{k}</dt><dd dir="auto">{v}</dd></div>)}</dl>
      </>}
      {what === 'pictures' && pictures.length > 0 && <>
        <h3>{t('Pictures in the title’s file')}</h3>
        <ul className="tf-pictures">{pictures.map((f) => <li key={f.name}><img src={BASE.replace(/\/api\/v2$/, '') + f.url} alt="" loading="lazy" /><bdi>{f.name.replace(/^images\//, '')}</bdi></li>)}</ul>
      </>}
    </div>
  )
}

export function TitleFile(props: TitleProps) {
  const heading = t('Scenes, subtitles and languages')
  return <AdminOnly heading={heading} close={props.close}><Loaded {...props} /></AdminOnly>
}

function Loaded(props: TitleProps) {
  const { itemId, close } = props
  const target = useTitleTarget(itemId)
  const [other, setOther] = useState<'details' | 'pictures' | null>(null)
  const heading = isHomeVideo(target.title?.libraryKind) ? t('Chapters, subtitles and languages') : t('Scenes, subtitles and languages')
  if (!target.title) return <Waiting heading={heading} failed={target.failed} retry={target.retry} close={close} />
  const { target: kind, id, name } = target.title
  const show = kind === 'show'
  const home = isHomeVideo(target.title.libraryKind)
  const parts: Part[] = [
    ...(show ? [] : [
      { id: 'scenes', label: home ? t('Chapters') : t('Intro and scenes'), body: () => <Scenes {...props} /> },
      { id: 'subtitles', label: t('Subtitles'), body: () => <Subtitles itemId={itemId} close={close} /> },
    ]),
    { id: 'languages', label: t('Languages'), body: () => <Languages {...props} /> },
    { id: 'details', label: t('Details'), body: () => <Lead target={kind} id={id} what="details" open={() => setOther('details')} /> },
    { id: 'pictures', label: t('Pictures'), body: () => <Lead target={kind} id={id} what="pictures" open={() => setOther('pictures')} /> },
    { id: 'file', label: t('File'), body: () => <FilePart target={kind} id={id} /> },
  ]
  return (
    <>
      <Editor heading={heading} name={name} parts={parts} close={close} />
      <Suspense fallback={null}>
        {other === 'details' && <EditDetails itemId={itemId} close={() => setOther(null)} onChanged={props.onChanged} />}
        {other === 'pictures' && <ArtworkPicker itemId={itemId} close={() => setOther(null)} onChanged={props.onChanged} />}
      </Suspense>
    </>
  )
}

/** A song's editor: its lyrics, its details and picture, its words in other languages, and its file. */
export function SongEditor(props: { http: Http; songId: string; title: string; close: () => void; saved?: () => void }) {
  const parts: Part[] = [
    { id: 'lyrics', label: t('Lyrics'), body: () => <Lyrics {...props} /> },
    { id: 'details', label: t('Details'), body: () => <MusicEdit kind="song" ids={[props.songId]} part="details" close={props.close} onChanged={props.saved} /> },
    { id: 'pictures', label: t('Pictures'), body: () => <MusicEdit kind="song" ids={[props.songId]} part="pictures" close={props.close} onChanged={props.saved} /> },
    { id: 'languages', label: t('Languages'), body: () => <Languages itemId={props.songId} close={props.close} onChanged={props.saved} /> },
    { id: 'file', label: t('File'), body: () => <FilePart target="item" id={props.songId} /> },
  ]
  return <Editor heading={t('Edit song')} name={props.title} parts={parts} close={props.close} />
}
