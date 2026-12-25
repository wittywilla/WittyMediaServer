// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The app's dialogs over a server page. Each comes when it is first opened, so a page's first paint carries none.

import { lazy, Suspense, type ComponentType } from 'react'
import type { ManageKey } from './manage'
import '../edit/edit.css'

export type Opened = { what: ManageKey; id: string; name: string }

const named = <P extends object>(load: () => Promise<ComponentType<P>>) => lazy(() => load().then((c) => ({ default: c })))

const EditDetails = named(() => import('../edit/EditDetails').then((m) => m.EditDetails))
const MatchDialog = named(() => import('../edit/MatchPanel').then((m) => m.MatchDialog))
const RefreshDialog = named(() => import('../edit/RefreshDialog').then((m) => m.RefreshDialog))
const LibraryRefreshDialog = named(() => import('../edit/RefreshDialog').then((m) => m.LibraryRefreshDialog))
const ArtworkPicker = named(() => import('../edit/ArtworkPicker').then((m) => m.ArtworkPicker))
const CanvasManager = named(() => import('../canvas/CanvasStudio').then((m) => m.CanvasManager))
const MarkersEditor = named(() => import('../edit/MarkersEditor').then((m) => m.MarkersEditor))
const FindIntros = named(() => import('../edit/FindIntros').then((m) => m.FindIntros))
const TitleExtrasDialog = named(() => import('../edit/TitleExtras').then((m) => m.TitleExtrasDialog))
const SubtitlesDialog = named(() => import('../edit/Subtitles').then((m) => m.SubtitlesDialog))
const TranslationsDialog = named(() => import('../edit/Translations').then((m) => m.TranslationsDialog))
const ShareDialog = named(() => import('../edit/ShareDialog').then((m) => m.ShareDialog))
const SaveDialog = named(() => import('../edit/SaveDialog').then((m) => m.SaveDialog))
const ScanDialog = named(() => import('../edit/ScanControl').then((m) => m.ScanDialog))
const BulkEdit = named(() => import('../edit/BulkEdit').then((m) => m.BulkEdit))
const CategoryEditor = named(() => import('../edit/CategoryEditor').then((m) => m.CategoryEditor))

export default function Dialogs({ opened: { what, id, name }, close, onChanged }: { opened: Opened; close: () => void; onChanged: () => void }) {
  const title = { itemId: id, close, onChanged }
  const library = { libraryId: id, close, onChanged }
  const draw = () => {
    switch (what) {
      case 'edit': return <EditDetails {...title} />
      case 'match': return <MatchDialog {...title} />
      case 'refresh': return <RefreshDialog {...title} />
      case 'artwork': return <ArtworkPicker {...title} />
      case 'canvas': return <CanvasManager itemId={id} close={close} />
      case 'markers': return <MarkersEditor {...title} />
      case 'intros': return <FindIntros {...title} />
      case 'extras': return <TitleExtrasDialog itemId={id} close={close} />
      case 'subtitles': return <SubtitlesDialog itemId={id} close={close} />
      case 'translations': return <TranslationsDialog {...title} />
      case 'share': return <ShareDialog itemId={id} close={close} />
      case 'save': return <SaveDialog {...title} />
      case 'libraryRefresh': return <LibraryRefreshDialog {...library} name={name} />
      case 'scan': return <ScanDialog libraryId={id} name={name} close={close} />
      case 'bulk': return <BulkEdit {...library} />
      case 'categories': return <CategoryEditor {...library} />
    }
  }
  return <Suspense fallback={null}>{draw()}</Suspense>
}
