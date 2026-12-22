// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A server-driven page in the app: asked for with renderScreen (wire.ts), drawn by the renderer (sdui/PageView.tsx).
// Going somewhere, back, a link, playing and a section's further items are the app's to do here. A command is posted to
// runCommand (POST /api/v2/commands/{op}) after what it asks first, and its Answer is carried out in order (commands.ts).

import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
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
import { ControlErrors } from '../../sdui/render/forms'
import { runCommand } from '../api/client.generated'
import { Failed } from '../api/http'
import { useSession } from '../session'
import { asksFirst, commandRequest, readReply, refreshSections, sectionOf, setControls, stepsOf, type Failure } from './commands'
import { CommandAsk, type Given } from './CommandAsk'
import type { Action, Document } from '../../sdui/screens'
import type { View } from '../../sdui/model'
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
  const { http } = useSession()
  const [errors, setErrors] = useState<Record<string, string>>({})
  const [failure, setFailure] = useState<Failure | null>(null)
  const [asking, setAsking] = useState<{ a: Action; from?: View } | null>(null)
  const running = useRef(false)
  const docRef = useRef(doc)
  docRef.current = doc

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

  // A command: posted with the screen and section it was pressed in, then its Answer carried out step by step.
  const run = useCallback(async (a: Action, from: View | undefined, given: Given = {}) => {
    if (!a.op || running.current) return
    running.current = true
    setFailure(null)
    const root = docRef.current?.root
    const body = commandRequest(page, a, root && from ? sectionOf(root, from.id) : undefined, given)
    let reply
    try {
      const r = await runCommand(http, a.op, body)
      reply = readReply(r.status, await r.json().catch(() => ({})))
    } catch (e) {
      reply = e instanceof Failed ? readReply(e.status, { detail: e.message || undefined, fix: e.fix, code: e.code }) : readReply(0, {})
    } finally { running.current = false }
    if (reply.kind === 'newer') { toast(t('This needs a newer server.'), { tone: 'warn' }); return }
    if (reply.kind === 'failed') { setFailure(reply.failure); return }
    setErrors({})
    for (const step of stepsOf(reply.answer)) {
      switch (step.do) {
        case 'errors': setErrors(step.errors); return
        case 'set': setDoc((was) => was && { ...was, root: setControls(was.root, step.values) }); break
        case 'replace': setDoc((was) => was && { ...was, root: step.nodes.reduce((r, node) => replaceNode(r, node.id, () => node), was.root) }); break
        // The whole page reads again; named sections come from a fresh read and only they change, so the rest of the
        // page keeps what it has drawn.
        case 'refresh':
          if (step.sections === 'page') setN((x) => x + 1)
          else {
            const ids = step.sections
            fetchPage(page, device, params).then(
              (fresh) => setDoc((was) => was && { ...was, root: refreshSections(was.root, fresh.root, ids) }),
              () => setN((x) => x + 1),
            )
          }
          break
        case 'go': actRef.current(step.action); break
        case 'close': nav(-1); break
        case 'message': toast(step.text, { tone: TONE[step.tone] }); break
      }
    }
  }, [http, page, nav, device, key]) // eslint-disable-line react-hooks/exhaustive-deps

  const actRef = useRef<(a: Action | undefined, from?: View) => void>(() => {})
  const act = useCallback((a: Action | undefined, from?: View) => {
    const step = plan(a)
    // Every command the server runs goes to it by its op (a module's as <module>:<name>); only the page's own (a tab, a
    // refresh) stay here.
    if (a?.type === 'command' && a.op && (step.do === 'request' || step.do === 'nothing')) {
      if (asksFirst(a)) setAsking({ a, from }); else void run(a, from)
      return
    }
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
  }, [nav, run, http])
  actRef.current = act

  const handlers = useMemo<Handlers>(() => ({
    act, more,
    setQuery: (change) => nav(withQuery(loc.pathname, loc.search, change), { replace: true }),
    busy: (id) => busy.has(id), failed: (id) => failed.has(id),
    menu: () => {},
  }), [act, more, nav, loc.pathname, loc.search, busy, failed])

  if (problem?.older) return <UpdateScreen older={problem.older} admin={!!user?.admin} />
  if (problem && !doc) return <LoadFailed what={t('This page')} why={why(problem.error)} retry={() => setN((x) => x + 1)} />
  if (!doc) return <Spinner />
  return (
    <ControlErrors.Provider value={errors}>
      {failure && <div className="sdui-problem" role="alert">
        <strong>{failure.title}</strong>
        {failure.detail && <p>{failure.detail}</p>}
        {failure.fix && <p className="muted">{failure.fix}</p>}
      </div>}
      <PageView doc={doc} device={device} handlers={handlers} />
      {asking && <CommandAsk action={asking.a} done={(given) => { const was = asking; setAsking(null); if (given) void run(was.a, was.from, given) }} />}
    </ControlErrors.Provider>
  )
}

const TONE = { info: 'neutral', success: 'ok', warning: 'warn', error: 'danger' } as const
