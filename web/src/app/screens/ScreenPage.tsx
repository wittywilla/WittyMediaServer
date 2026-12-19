// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A server-driven page in the app: asked for with renderScreen (wire.ts), drawn by the renderer (sdui/PageView.tsx).
// Going somewhere, back, a link, playing and a section's further items are the app's to do here. Commands wait for the
// server's route; until then they say so instead of doing nothing.

import { useCallback, useEffect, useMemo, useState } from 'react'
import { useLocation, useNavigate } from 'react-router-dom'
import { t } from '../../i18n'
import { toast } from '../../ui/Toast'
import { fetchItems, fetchPage, kept, onChange, remember } from '../../sdui/client'
import { SduiError } from '../../sdui/errors'
import { act as actOn } from '../../sdui/frame/act'
import { applyItems, moreOf } from '../../sdui/model'
import { findNode, PageView, replaceNode, type Handlers } from '../../sdui/PageView'
import { UpdateScreen } from '../../sdui/render/UpdateScreen'
import { plan, withQuery } from '../../sdui/routes'
import type { Action, Document } from '../../sdui/screens'
import { useDevice } from '../../sdui/useDevice'
import { useHost } from '../../sdui/host'
import { VersionError, type Older } from '../../sdui/version'
import { useSession } from '../session'
import { playFor } from '../views/catalog'
import { streamPath } from '../player/media'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'

type Problem = { status: number; message: string; older?: Older; error: unknown }
const problemOf = (e: unknown): Problem => ({
  status: e instanceof SduiError ? e.status : e instanceof VersionError ? 426 : 0,
  message: (e as Error).message,
  older: e instanceof VersionError ? e.older : undefined,
  error: e,
})

export default function ScreenPage({ page, params }: { page: string; params: Record<string, string> }) {
  const device = useDevice()
  const { user } = useHost()
  const nav = useNavigate()
  const loc = useLocation()
  const { http } = useSession()
  const key = JSON.stringify(params)
  const [doc, setDoc] = useState<Document | null>(() => kept(page, device, params))
  const [problem, setProblem] = useState<Problem | null>(null)
  const [busy, setBusy] = useState<Set<string>>(() => new Set())
  const [failed, setFailed] = useState<Set<string>>(() => new Set())
  const [n, setN] = useState(0)

  useEffect(() => onChange(() => setN((x) => x + 1)), [])
  useEffect(() => {
    const stop = new AbortController()
    setProblem(null)
    fetchPage(page, device, params, { signal: stop.signal }).then(setDoc, (e) => { if (!stop.signal.aborted) setProblem(problemOf(e)) })
    return () => stop.abort()
  }, [page, key, device, n]) // eslint-disable-line react-hooks/exhaustive-deps

  const more = useCallback((sectionId: string, url?: string, replace?: boolean) => {
    // Without an address, the section's own further items.
    const node = doc ? findNode(doc.root, sectionId) : null
    const from = url || (node && moreOf(node)?.url)
    if (!from) return
    setBusy((b) => new Set(b).add(sectionId))
    fetchItems(from, device).then((answer) => {
      setFailed((f) => { const x = new Set(f); x.delete(sectionId); return x })
      setDoc((was) => {
        if (!was) return was
        const next = { ...was, root: replaceNode(was.root, sectionId, (node) => applyItems(node, { ...answer, replace: replace || answer.replace })) }
        remember(page, device, params, next)
        return next
      })
    }, (e) => {
      if (e instanceof VersionError) setProblem(problemOf(e))
      else setFailed((f) => new Set(f).add(sectionId))
    }).finally(() => setBusy((b) => { const x = new Set(b); x.delete(sectionId); return x }))
  }, [device, page, key, doc]) // eslint-disable-line react-hooks/exhaustive-deps

  const act = useCallback((a: Action | undefined) => {
    const step = plan(a)
    if (step.do === 'go' || step.do === 'layer' || step.do === 'back' || step.do === 'open') {
      actOn(a, { go: (to) => nav(to), back: () => nav(-1), open: (url) => window.open(url, '_blank', 'noopener,noreferrer') })
      return
    }
    if (step.do === 'refresh') { setN((x) => x + 1); return }
    // A module's player view when one claims the item's kind (a game), else the app's own player. The action may say
    // the kind (params.kind); else playFor asks the item, and only when some module plays anything.
    if (step.do === 'play') {
      const kind = typeof a?.params?.kind === 'string' ? a.params.kind : undefined
      void playFor(http, step.item, step.resume, kind).then((to) => nav(to))
      return
    }
    // A stream the server gives by address (plan checked it is this server's), in the app's own player.
    if (step.do === 'stream') { nav(streamPath(step.url, { ...(step.title ? { title: step.title } : {}), muted: step.muted })); return }
    if (step.do === 'nothing') return
    toast(t('This needs a newer server.'), { tone: 'warn' })
  }, [nav, http])

  const handlers = useMemo<Handlers>(() => ({
    act, more,
    setQuery: (change) => nav(withQuery(loc.pathname, loc.search, change), { replace: true }),
    busy: (id) => busy.has(id), failed: (id) => failed.has(id),
    menu: () => {},
  }), [act, more, nav, loc.pathname, loc.search, busy, failed])

  if (problem?.older) return <UpdateScreen older={problem.older} admin={!!user?.admin} />
  if (problem && !doc) return <LoadFailed what={t('This page')} why={why(problem.error)} retry={() => setN((x) => x + 1)} />
  if (!doc) return <Spinner />
  return <PageView doc={doc} device={device} handlers={handlers} />
}
