// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Where a page asks for one of the app's own rich views (docs/SDUI.md, "NativeView"): the TV guide's grid and cover
// flow. Where the view can't be shown here (the library isn't one this profile has), what the page put inside the
// NativeView is drawn instead. A module's own web view (`<module>.<name>`) needs a sandboxed frame this app doesn't
// have yet, so it doesn't ask for them (no "moduleViews" capability) and draws a module view's sections instead.

import { lazy, useEffect, useMemo, useState, type ReactNode } from 'react'
import { useNavigate } from 'react-router-dom'
import { api, type Album } from '../../api'
import { Placeholder } from '../../components/common'
import { albumLink, coverUrl } from '../../pages/music/parts'
import CoverFlow, { type Cover } from '../../pages/music/CoverFlow'
import { useApp } from '../../state'
import { t, tk } from '../../i18n'

const GuidePage = lazy(() => import('../../pages/tv/GuidePage'))

export default function NativeViewHost({ view, library, inert, children }: { view: string; library: string; inert: boolean; children: ReactNode }) {
  const { libraries } = useApp()
  // A module's own view: its sections stand for it.
  if (view.includes('.') && !inert) return <div className="sdui-stack">{children}</div>
  const lib = libraries.find((l) => String(l.id) === library)
  // A drawing of the page, in the editor: the view's name stands for it.
  if (inert) return <div className="sdui-native-stand" role="img" aria-label={t('The app’s own view: {name}', { name: NAMES[view] ? t(NAMES[view]) : view })}><b>{NAMES[view] ? t(NAMES[view]) : view}</b><span className="muted">{t('The app’s own view is shown here.')}</span></div>
  if (view === 'guide') return <div className="sdui-native" data-sdui-native="guide"><GuidePage /></div>
  if (view === 'coverFlow' && lib) return <div className="sdui-native" data-sdui-native="coverFlow"><Covers libId={lib.id} tall={lib.type === 'audiobooks'} /></div>
  return <div className="sdui-stack">{children}</div>
}

const NAMES: Record<string, string> = { guide: tk('TV guide'), coverFlow: tk('Cover flow') }

function Covers({ libId, tall }: { libId: number; tall: boolean }) {
  const nav = useNavigate()
  const [albums, setAlbums] = useState<Album[] | null>(null)
  const [failed, setFailed] = useState(false)
  useEffect(() => {
    let live = true
    setAlbums(null); setFailed(false)
    api.get<Album[]>(`/music/albums?library=${libId}`).then((a) => { if (live) setAlbums(a || []) }).catch(() => { if (live) setFailed(true) })
    return () => { live = false }
  }, [libId])
  const covers = useMemo<Cover<Album>[]>(() => (albums || []).map((a) => ({ key: a.artist + '\u0000' + a.title, url: coverUrl(a.coverItem), label: [a.title, a.artist].filter(Boolean).join(', '), item: a })), [albums])
  if (failed) return <p className="sdui-error" role="alert">{t('Couldn’t load this')}</p>
  if (!albums) return <div className="loading-box" role="status" aria-label={t('Loading')}><div className="spinner" /></div>
  if (!covers.length) return <p className="muted sdui-empty">{t('Nothing here yet.')}</p>
  return <CoverFlow covers={covers} tall={tall} onOpen={(c) => nav(albumLink(libId, c.item))} fallback={(c) => <Placeholder title={c.item.title || t('Unknown')} />} />
}
