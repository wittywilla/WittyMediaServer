// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A server-driven page, from asking for it to carrying out what is pressed on it
// (docs/SDUI.md). The drawing is render/; the rules are model.ts, routes.ts, focus.ts.

import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { Link, useLocation, useNavigate } from 'react-router-dom'
import { announce } from '../a11y'
import { SduiError } from './errors'
import { api, downloadFile, dvdStartMode, insertFxOn, isDisc, type Item } from '../api'
import { useAudio, type AudioMode } from '../audio/player'
import { EmptyState, LoadError } from '../components/common'
import { IconInfo, IconTune } from '../icons'
import { useOpenItem } from '../openItem'
import { toast, useApp } from '../state'
import { LinkButton } from '../ui/Button'
import { fetchItems, fetchPage, kept, onChange, remember, bump } from './client'
import { deviceKey, type Device } from './device'
import { applyItems, moreOf, type View, type ViewOf } from './model'
import { hasTools, nativeInstead } from './native'
import { plan, withQuery } from './routes'
import { requestOf } from './oldCommands'
import { changedRows, refreshDelay, sectionRetryDelay } from './refresh'
import { UpdateScreen } from './render/UpdateScreen'
import { VersionError, type Older } from './version'
import { useTvMode } from '../tvmode/mode'
import { OnAComputer, OnAComputerDialog } from '../tvmode/OnAComputer'
import type { Action, Document } from './screens'
import { useDevice } from './useDevice'
import { ask } from '../ui/Overlay'
import { date, t, said } from '../i18n'
import { findNode, PageView, replaceNode, carryOver, type Handlers } from './PageView'

// Module bundles import this from here (moduleApp.ts, WittyModule kit/web/app-exports.json).
export { findNode, PageView } from './PageView'
const Customise = lazy(() => import('./Customise'))
const CardMenu = lazy(() => import('./render/CardMenu'))
const ScreenHost = lazy(() => import('./render/ScreenHost'))
const LayerHost = lazy(() => import('./render/LayerHost'))
const PageTools = lazy(() => import('./extras/PageTools'))

// ---------------------------------------------------------------- the page, live

type Problem = { status: number; message: string; older?: Older }
const problemOf = (e: unknown): Problem => ({ status: e instanceof SduiError ? e.status : e instanceof VersionError ? 426 : 0, message: (e as Error).message, older: e instanceof VersionError ? e.older : undefined })

export default function SduiPage({ page, params, fallback }: { page: string; params: Record<string, string>; fallback?: ReactNode }) {
  const device = useDevice()
  const { libraries, user } = useApp()
  const nav = useNavigate()
  const loc = useLocation()
  const audio = useAudio()
  const opener = useOpenItem()
  const key = page + '?' + JSON.stringify(params)
  const tvMode = useTvMode()
  const [doc, setDoc] = useState<Document | null>(() => kept(page, device, params))
  const [problem, setProblem] = useState<Problem | null>(null)
  const [busy, setBusy] = useState<Set<string>>(() => new Set())
  const [failed, setFailed] = useState<Set<string>>(() => new Set())
  const [customising, setCustomising] = useState(false)
  const [menu, setMenu] = useState<{ card: ViewOf<'Card'>; x: number; y: number } | null>(null)
  const [screen, setScreen] = useState<{ screen: string; item: string; title: string } | null>(null)
  // A page shown over this one (navigate with as "layer"): the game's quick menu.
  const [layer, setLayer] = useState('')
  const [tick, setTick] = useState(0)
  // quiet: the next ask is the page's own refresh (meta.refreshSec), drawn with no placeholders,
  // busy state or error view. settled counts answers, so the next refresh waits for the last one.
  const quiet = useRef(false)
  const [settled, setSettled] = useState(0)
  const drawn = useRef<Document | null>(doc)
  drawn.current = doc
  const dkey = deviceKey(device, window.innerWidth)

  // Ask for the page: at once what was kept, then what it is now.
  useEffect(() => {
    const ctl = new AbortController()
    const still = quiet.current
    quiet.current = false
    const had = kept(page, device, params)
    if (had && had !== drawn.current && drawn.current?.page.id !== had.page.id) setDoc(had)
    if (!still) setBusy((b) => new Set(b).add('page'))
    fetchPage(page, device, params, { signal: ctl.signal }).then((d) => {
      // A page that was in progress and now isn't (a scan finished): say how it ended, once.
      const was = drawn.current
      if (was && was.page.id === d.page.id && refreshDelay(was) && !refreshDelay(d)) {
        const line = changedRows(was.root, d.root)[0]
        if (line) announce(line)
      }
      setProblem(null)
      setFailed((f) => (f.size ? new Set() : f))
      setDoc((was) => (was && was.meta?.etag === d.meta?.etag && was.page.id === d.page.id && was.page.route === d.page.route ? was : carryOver(d, was)))
    }).catch((e) => {
      // A refresh that didn't arrive leaves the page as it is; the next one tries again.
      if (ctl.signal.aborted || (still && !(e instanceof VersionError))) return
      setProblem(problemOf(e))
    }).finally(() => {
      if (ctl.signal.aborted) return
      if (!still) setBusy((b) => { const n = new Set(b); n.delete('page'); return n })
      setSettled((n) => n + 1)
    })
    return () => ctl.abort()
  }, [key, dkey, tick]) // eslint-disable-line react-hooks/exhaustive-deps

  // A different page: nothing of the last one stays.
  const lastKey = useRef(key)
  if (lastKey.current !== key) {
    lastKey.current = key
    const had = kept(page, device, params)
    if (doc && (!had || had.page.id !== doc.page.id || had.page.route !== doc.page.route)) { setDoc(had); setProblem(null) }
  }

  // Again after its time to live, while the page is being looked at; and when something
  // it shows was changed from here.
  const ttl = doc?.meta?.ttlSeconds || 0
  useEffect(() => {
    if (!ttl) return
    const t = setInterval(() => { if (!document.hidden) setTick((n) => n + 1) }, Math.max(15, ttl) * 1000)
    return () => clearInterval(t)
  }, [ttl, key])
  useEffect(() => onChange(() => setTick((n) => n + 1)), [])
  // Something on the page is in progress (meta.refreshSec): ask again that long after each answer,
  // quietly, only while the page is open and the tab is showing; once at once when it shows again.
  // Closing the page or layer unmounts this and stops it; an answer without the hint ends it.
  const refreshMs = refreshDelay(doc)
  useEffect(() => {
    if (!refreshMs) return
    let t = 0
    const again = () => { quiet.current = true; setTick((n) => n + 1) }
    if (!document.hidden) t = window.setTimeout(again, refreshMs)
    const seen = () => { window.clearTimeout(t); if (!document.hidden) again() }
    document.addEventListener('visibilitychange', seen)
    return () => { window.clearTimeout(t); document.removeEventListener('visibilitychange', seen) }
  }, [refreshMs, key, settled])
  // Offline: try again every few seconds, so the page comes back by itself.
  useEffect(() => {
    if (problem?.status !== 0) return
    const t = setTimeout(() => setTick((n) => n + 1), 5000)
    return () => clearTimeout(t)
  }, [problem])

  // A section that failed: how often, when it may be asked again by itself, and its timer. Asked
  // again only after its wait (1, 2, 5, then every 15 s), and its error stays up meanwhile rather
  // than flickering with each try. Retry (now) asks at once.
  const tries = useRef(new Map<string, { n: number; next: number; timer: number }>())
  useEffect(() => () => { tries.current.forEach((x) => window.clearTimeout(x.timer)); tries.current.clear() }, [key])
  const more = useCallback(function more(sectionId: string, url?: string, replace?: boolean, now?: boolean) {
    const d = drawn.current
    const node = d ? findNode(d.root, sectionId) : null
    const from = url || (node && moreOf(node)?.url)
    if (!d || !node || !from) return
    const tried = tries.current.get(sectionId)
    if (tried && !now && Date.now() < tried.next) return // its timer asks when the wait is over
    let going = false
    setBusy((b) => { if (b.has(sectionId)) { going = true; return b } return new Set(b).add(sectionId) })
    if (going) return
    if (tried) window.clearTimeout(tried.timer)
    if (now) setFailed((f) => { if (!f.has(sectionId)) return f; const n = new Set(f); n.delete(sectionId); return n })
    fetchItems(from, device).then((answer) => {
      tries.current.delete(sectionId)
      setFailed((f) => { if (!f.has(sectionId)) return f; const n = new Set(f); n.delete(sectionId); return n })
      setDoc((was) => {
        if (!was) return was
        const next = { ...was, root: replaceNode(was.root, sectionId, (n) => applyItems(n, { ...answer, replace: replace || answer.replace })) }
        remember(page, device, params, next)
        return next
      })
    }).catch((e) => {
      if (e instanceof VersionError) { setProblem(problemOf(e)); return }
      setFailed((f) => (f.has(sectionId) ? f : new Set(f).add(sectionId)))
      const n = (tries.current.get(sectionId)?.n || 0) + 1
      const wait = sectionRetryDelay(n)
      const timer = window.setTimeout(() => more(sectionId, url, replace), wait)
      tries.current.set(sectionId, { n, next: Date.now() + wait, timer })
    }).finally(() => setBusy((b) => { const n = new Set(b); n.delete(sectionId); return n }))
  }, [device, page, key]) // eslint-disable-line react-hooks/exhaustive-deps

  const setQuery = useCallback((change: Record<string, string>) => {
    nav(withQuery(loc.pathname, loc.search, change), { replace: true })
  }, [nav, loc.pathname, loc.search])

  // Start playing with the app's own player: what kind of thing it is decides which.
  const play = useCallback(async (id: string, resume: boolean, shuffle?: boolean, enqueue?: boolean) => {
    try {
      const it = await api.get<Item>(`/items/${encodeURIComponent(id)}`)
      if (it.kind === 'audio') {
        const type = libraries.find((l) => l.id === it.libraryId)?.type
        const mode = (type === 'audiobooks' || type === 'podcasts' ? type : 'music') as AudioMode
        // A track of an album plays the album from there; Shuffle plays all of it in a new order, and Add to queue
        // puts all of it after what is playing.
        let queue: Item[] = []
        if (it.album) queue = await api.get<Item[]>(`/music/tracks?library=${it.libraryId}&artist=${encodeURIComponent(it.albumArtist || it.artist || '')}&album=${encodeURIComponent(it.album)}`).catch(() => [])
        if (!queue.length) queue = [it]
        if (enqueue) { audio.enqueue(queue); const said = t('Added to the queue'); toast(said, { tone: 'ok' }); announce(said); return }
        if (shuffle) {
          const mixed = [...queue]
          for (let i = mixed.length - 1; i > 0; i--) { const j = Math.floor(Math.random() * (i + 1)); [mixed[i], mixed[j]] = [mixed[j], mixed[i]] }
          audio.play(mixed, 0, mode)
          return
        }
        const at = queue.findIndex((t) => t.id === it.id)
        audio.play(queue, Math.max(0, at), mode)
        return
      }
      if (isDisc(it)) { nav(resume ? `/play/${it.id}?mode=${dvdStartMode(it)}${insertFxOn(it) ? '&insert=1' : ''}` : `/play/${it.id}?mode=title&start=0`); return }
      if (!resume && it.kind !== 'book' && it.kind !== 'game' && it.kind !== 'cd-image') { nav(`/play/${it.id}?start=0`); return }
      opener.open(it)
    } catch (e) { toast((e as Error).message, { tone: 'danger' }) }
  }, [audio, libraries, nav, opener])

  const actNow = useCallback((a: Action | undefined, from?: View) => {
    const asked = plan(a, { externalLinks: drawn.current?.layout?.externalLinks })
    const step = asked.do === 'command' && a ? requestOf(a) : asked
    switch (step.do) {
      case 'go': nav(step.to); break
      case 'layer': setLayer(step.to); break
      case 'back': nav(-1); break
      case 'play': play(step.item, step.resume, step.shuffle); break
      case 'queue': play(step.item, false, false, true); break
      case 'open': window.open(step.url, '_blank', 'noopener,noreferrer'); break
      case 'tab': setQuery({ tab: step.tab }); break
      case 'refresh': setTick((n) => n + 1); break
      case 'screen': {
        if (step.screen === 'download' && step.item && /^\d+$/.test(step.item)) { downloadFile(`/items/${step.item}/original`, from?.label || 'download').catch((e) => toast((e as Error).message, { tone: 'danger' })); break }
        if (step.screen === 'nowPlaying') { document.querySelector<HTMLElement>('.audio-bar [data-open-full], .audio-bar .ab-open')?.click(); break }
        if (step.item) setScreen({ screen: step.screen, item: step.item, title: from?.text.title || from?.label || drawn.current?.page.title || '' })
        break
      }
      // The game player's own panels answer these: it listens for the event.
      case 'client': window.dispatchEvent(new CustomEvent('wms:command', { detail: { op: step.op, params: step.params } })); break
      case 'request':
        (step.method === 'POST' ? api.post(step.path, step.body) : step.method === 'PUT' ? api.put(step.path, step.body) : api.del(step.path)).then(() => {
          const said = a?.op === 'watchLater.add' ? t('Added to Watch later') : a?.op === 'watched.set' ? t('Marked as watched') : a?.op === 'watched.clear' ? t('Marked as not watched') : t('Done')
          toast(said, { tone: 'ok' }); announce(said)
          bump()
        }).catch((e) => toast((e as Error).message, { tone: 'danger' }))
        break
    }
  }, [nav, play, setQuery])
  // A command with a question asks it first, with Cancel beside, and runs only on a yes.
  const act = useCallback((a: Action | undefined, from?: View) => {
    if (a?.confirm) { void ask({ title: said(a.confirm), confirm: from?.text.title || from?.label || t('Yes') }).then((yes) => { if (yes) actNow({ ...a, confirm: undefined }, from) }); return }
    actNow(a, from)
  }, [actNow])

  const handlers = useMemo<Handlers>(() => ({
    act, more, setQuery,
    busy: (id) => busy.has(id), failed: (id) => failed.has(id),
    menu: (card, at) => setMenu({ card, ...at }),
  }), [act, more, setQuery, busy, failed])

  // Another version of SDUI: nothing of it is drawn, not even what was kept.
  if (problem?.older) return <UpdateScreen older={problem.older} admin={!!user?.isAdmin} />
  if (problem && (!doc || problem.status === 404 || problem.status === 403)) {
    if (problem.status === 404) {
      return <><h1 className="sr-only">{t('Not available')}</h1><EmptyState icon={<IconInfo />} title={t('This isn’t available')} text={t('It may have been removed, or this profile may not be allowed to see it.')} action={<LinkButton variant="primary" to="/">{t('Go to Home')}</LinkButton>} /></>
    }
    if (problem.status === 0) return <LoadError what={t('This page')} onRetry={() => setTick((n) => n + 1)} />
    return <div role="alert"><EmptyState icon={<IconInfo />} title={t('This page didn’t load')} text={problem.message} action={<button type="button" className="btn primary" onClick={() => setTick((n) => n + 1)}>{t('Try again')}</button>} /></div>
  }
  if (!doc) return <PageLoading device={device} />
  // One of the app's own screens stands in for this page (native.ts says when).
  if (fallback && nativeInstead(doc, libraries)) return <>{fallback}</>

  const personal = doc.personal
  const canCustomise = !!personal?.editable && (personal.allow || []).length > 0 && (personal.sections || []).length > 0
  const st = doc.screenTime
  // A page that says it isn't for a television (its tv level, docs/TV-MODE.md) is the card that says
  // to use a computer there; one that says view is shown with its controls off.
  if (tvMode && (doc.page.tv === 'desktopOnly' || doc.page.tv === 'view')) {
    return <OnAComputer level={doc.page.tv} title={doc.page.title ? said(doc.page.title) : t('This page')} path={loc.pathname + loc.search}><PageView doc={doc} device={device} handlers={handlers} /></OnAComputer>
  }
  return (
    <>
      <PageView doc={doc} device={device} handlers={handlers}>
        {hasTools(doc, libraries) && <Suspense fallback={null}><PageTools doc={doc} /></Suspense>}
        {doc.meta?.source === 'draft' && <div className="ui-notice info sdui-draft" role="status"><div className="ui-notice-text"><strong>{t('This is the draft')}</strong><span>{t('Only you see it. Publish it from Settings, Pages and menu.')}</span></div><Link className="btn sm" to="/settings/pages">{t('Open the editor')}</Link></div>}
        {st && (
          <div className="ui-notice warn sdui-screentime" role="status">
            <div className="ui-notice-text"><strong>{t('Screen time is over')}</strong><span>{said(st.message) || t('This profile can’t watch any more right now.')}{st.nextAt ? ' ' + t('You can watch again at {time}.', { time: date(st.nextAt * 1000, { hour: 'numeric', minute: '2-digit' }) }) : ''}</span></div>
          </div>
        )}
      </PageView>
      {/* Live TV is WittyTV's own screen from edge to edge: it changes in Settings, Pages and menu, not from under it. */}
      {(canCustomise || user?.isAdmin) && doc.page.kind !== 'livetv' && (
        <div className="home-foot sdui-foot">
          {canCustomise && <button type="button" className="btn sm ghost" data-tv-options aria-haspopup="dialog" onClick={() => setCustomising(true)} title={t('Rearrange, hide or pin the sections of this page')}><IconTune /> {t('Customise this page')}</button>}
          {user?.isAdmin && !device.capabilities.includes('touch') && device.formFactor !== 'tv' && <Link className="btn sm ghost" to={`/settings/pages/${encodeURIComponent(doc.page.id)}`} title={t('Change this page for everyone')}>{t('Edit for everyone')}</Link>}
        </div>
      )}
      <Suspense fallback={null}>
        {customising && personal && (tvMode ? <OnAComputerDialog part="page.customise" onClose={() => setCustomising(false)} /> : <Customise doc={doc} onClose={() => setCustomising(false)} />)}
        {menu && <CardMenu card={menu.card} x={menu.x} y={menu.y} act={act} onClose={() => setMenu(null)} />}
        {screen && <ScreenHost {...screen} onClose={() => setScreen(null)} />}
        {layer && <LayerHost to={layer} onClose={() => setLayer('')} />}
      </Suspense>
    </>
  )
}

// A whole page arriving for the first time, in the shape of what is coming: a title and a poster for a title's page,
// a header and a grid for a library, rows of cards for anything else (Home, shelves). The same shapes at every size.
export function PageLoading({ device }: { device: Device }) {
  const still = device.capabilities.includes('reducedMotion')
  const path = useLocation().pathname
  const line = (w: string, h = '1em') => <i className="skel" style={{ width: w, height: h }} />
  const card = (i: number) => <div key={i} className="card sdui-ph"><div className="poster"><i className="skel" /></div></div>
  const detail = path.startsWith('/item/') || path.startsWith('/show/')
  const library = path.startsWith('/library/')
  return (
    <div className={'sdui sdui-loading skeleton-grid' + (still ? ' still' : '')} role="status" aria-label={t('Loading')} aria-busy="true">
      {detail ? (
        <div className="hub sdui-loading-detail" aria-hidden="true">
          <i className="skel skel-detail-poster" />
          <div className="skel-lines">{line('5rem', '0.75rem')}{line('60%', '2rem')}{line('40%')}<div className="skel-actions">{line('9rem', 'var(--control-h)')}{line('6rem', 'var(--control-h)')}</div>{line('100%')}{line('100%')}{line('70%')}</div>
        </div>
      ) : library ? (
        <div className="hub" aria-hidden="true">
          <div className="hub-head">{line('9rem', '1.75rem')}</div>
          <div className="skel-chips">{line('4.5rem', '2rem')}{line('7rem', '2rem')}{line('6rem', '2rem')}</div>
          <div className="row sdui-loading-grid">{Array.from({ length: 12 }, (_, i) => card(i))}</div>
        </div>
      ) : [0, 1, 2].map((r) => (
        <div className="hub" key={r} aria-hidden="true">
          <div className="hub-head"><i className="skel sdui-skel-title" /></div>
          <div className="row">{Array.from({ length: 8 }, (_, i) => card(i))}</div>
        </div>
      ))}
    </div>
  )
}

