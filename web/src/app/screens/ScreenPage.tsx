// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A server-driven page in the app: asked for with renderScreen (wire.ts), drawn by the renderer (sdui/PageView.tsx).
// Going somewhere, back, a link, playing and a section's further items are the app's to do here. A command is posted to
// runCommand (POST /api/v2/commands/{op}) after what it asks first, and its Answer is carried out in order (commands.ts).

import { lazy, Suspense, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode, useLayoutEffect } from 'react'
import { createPortal } from 'react-dom'
import { Navigate, useLocation, useNavigate, useNavigationType } from 'react-router-dom'
import { said, t, tx } from '../../i18n'
import { toast } from '../../ui/Toast'
import { Button, LinkButton } from '../../ui/Button'
import { EmptyState } from '../../ui/EmptyState'
import { CollectionTools } from '../browse/CollectionTools'
import { videoKind, videoPath } from '../browse/model.ts'
import { mayMakeCollection, mayManage, maySave } from '../edit/rules.ts'
import { Customise } from './Customise'
import { useInSettings } from '../shared/settings/open'
import { keptInside } from '../shared/settings/inside'
import { withAddLibrary, EmptyHome, Greeting, saysTitle, ScanningLine, ShufflePlace, Welcome } from './Home'
import { AppLibraries } from './libraries'
import { LibraryViews } from './LibraryViews'
import { onQueue } from '../music/queueVersion'
import { AHEAD_PATH, prepareAhead, useMayPrepare } from '../music/ahead'
import { MusicSide } from './MusicSide'
import { MoreFilters, SHELVED, type BarFilter } from './MoreFilters'
import { PageSkeleton } from './PageSkeleton'
import { emptyHome, emptyLibrary, noResults } from './outcome'
import { AfterSearch, BeforeAsk } from '../../sdui/render/context'
import { fetchItems, fetchPage, kept, onChange, remember } from '../../sdui/client'
import { SduiError } from '../../sdui/errors'
import { act as actOn } from '../../sdui/frame/act'
import { useFramePage } from '../../sdui/frame/pageDocument'
import { applyItems, jumpedOf, moreOf, prependItems } from '../../sdui/model'
import { findNode, PageView, replaceNode, type Handlers } from '../../sdui/PageView'
import { firstOf, ROW_FILTERS } from '../../sdui/model'
import { UpdateScreen } from '../../sdui/render/UpdateScreen'
import { plan, withQuery } from '../../sdui/routes'
import { ControlErrors, ControlSets } from '../../sdui/render/forms'
import { addToQueue, queueCollection, startQueue, getAppChoices, getCollection, getItem, getMyLimits, getSongRadio, runCommand } from '../api/client.generated'
import { playQueued } from '../music/request'
import { mediaKind } from '../remote/rules'
import { useRemote } from '../remote/RemoteProvider'
import { Failed } from '../api/http'
import { useMe, useSession } from '../session'
import { asksFirst, commandRequest, readReply, refreshSections, sectionOf, setControls, stepsOf, type Failure, playsQueue } from './commands'
import { CommandAsk, type Given } from './CommandAsk'
import { CopyByHand } from './CopyByHand'
import { Layer } from './Layer'
import { copyText, pickFile, saveFile } from './files'
import { sendUpload } from '../api/upload'
import type { Action, Document, Node } from '../../sdui/screens'
import type { View } from '../../sdui/model'
import { useDevice } from '../../sdui/useDevice'
import { useHost } from '../../sdui/host'
import { VersionError, type Older } from '../../sdui/version'
import { openBook, playFor, playSoon } from '../views/catalog'
import { playerSoon, playerWhenIdle } from '../player/ready'
import { playsOf } from './title'
import { refusalOf, type Refusal } from '../read/refusal'
import { Notice } from '../../ui/Notice'
import Dialogs, { type Opened } from './Dialogs'
import { Manage, useHomeVideo } from './ManageMenu'
import { aboutPage, bookOf, isMusic, manageEntries, VIDEO_LIBRARIES, type About, type ManageKey, type Sharing } from './manage'
import { cardsChanged, Selection } from '../../sdui/selection'
import { PickContext } from '../../sdui/render/pick'
import { ModuleActions } from '../settings/ModuleActions'
import { actionsFor } from '../settings/actionModel.ts'
import { useModuleKind } from '../settings/useModuleKind'
import { readModuleActions } from '../settings/moduleMenus'
import { useModuleRun } from '../settings/moduleRun'
import { offerTitleActions, titleBar, type OwnAction } from '../../sdui/render/detailActions'
import { useChanges } from '../events'
import { useReload } from '../forms'
import { nativeScreen, ownAddress } from './natives'
import { missingWords } from './words'
import { modulePlayPath } from '../listen/modulePlay'
import { streamPath, playPath } from '../player/media'
import { LoadFailed, Spinner } from '../ui/parts'
import { IconBrush, IconDisc, IconEdit, IconHistory, IconImage, IconInfo, IconLink, IconMic, IconPlug, IconPlus, IconRefresh, IconSearch, IconStack, IconSubs, IconWand } from '../../icons'
import { useTvMode } from '../../tvmode/mode'
import { useTitle } from '../ui/a11y'
import { why } from '../words'

const SearchExtras = lazy(() => import('./SearchExtras'))
// The app's own results go with a plain search: under a chosen kind or year they would not follow it.
const searched = (params: Record<string, string>): params is Record<string, string> & { q: string } =>
  (params.q?.trim().length ?? 0) >= 2 && Object.entries(params).every(([k, v]) => k === 'q' || !v || (k === 'tab' && v === 'all'))

type Problem = { status: number; message: string; older?: Older; error: unknown }
const problemOf = (e: unknown): Problem => ({
  status: e instanceof SduiError ? e.status : e instanceof VersionError ? 426 : 0,
  message: (e as Error).message,
  older: e instanceof VersionError ? e.older : undefined,
  error: e,
})

/** Where a page is when that isn't the window's own address: in a layer over another page (Layer.tsx). */
// Brought into view, a message ends above whatever stands at the foot: the phone's bar, the mini player.
const ABOVE_FOOT = { scrollMarginBlockEnd: 'calc(var(--frame-bottom, 0px) + var(--tabbar-space) + var(--dock-space) + var(--sp-3))' }

/** An empty library's own way to its folders, drawn beside the server's button in the empty message. */
function CheckFolders() {
  const [slot, setSlot] = useState<Element | null>(null)
  useLayoutEffect(() => { const now = document.querySelector('.sdui-empty-state'); if (now !== slot) setSlot(now) })
  const link = <LinkButton size="sm" to="/settings/libraries">{t('Check its folders')}</LinkButton>
  return slot ? createPortal(link, slot) : <div className="screen-bar">{link}</div>
}

export type Place = {
  pathname: string
  search: string
  change: (query: Record<string, string>) => void
  layer: (to: string) => void
  back: () => void
  close: () => void
  /** An Answer's `set` is for the page under it. */
  set: (values: Record<string, unknown>) => void
  title: (title: string) => void
}

// The window is named after the page once it is drawn. A page in a layer leaves the title to the one under it.
function WindowTitle({ name }: { name: string }) {
  useTitle(name)
  return null
}

type PageProps = { page: string; params: Record<string, string>; place?: Place }

// Choosing many titles of a library (app/select): its keys, its box and its bar come with a video library.
const SelectLayer = lazy(() => import('../select/SelectLayer'))
// A scan says a library changed many times over: its page is read again at most this often.
const SCAN_REREAD_MS = 3000

/** A page read again while someone is in it: what they had loaded further down a section stays, after its fresh first page. */
function keepLoaded(was: Node, fresh: Node): Node {
  const old = new Map<string, Node>()
  const index = (n: Node) => { old.set(n.id, n); n.children?.forEach(index) }
  index(was)
  const walk = (n: Node): Node => {
    const had = old.get(n.id)
    // Not filled in yet in the fresh page: what is drawn stays.
    if (had && n.state === 'deferred' && had.state !== 'deferred') return had
    const kids = had?.children ?? []
    if (had && moreOf(n) && kids.length > (n.children?.length ?? 0)) {
      const ids = new Set(n.children?.map((c) => c.id))
      // A list that was jumped into (by letter) doesn't begin where the fresh one does: it is left as it is.
      if (!ids.has(kids[0].id)) return had
      const props: Record<string, unknown> = { ...n.props, more: moreOf(had) }
      if (!props.more) delete props.more
      return { ...n, props, children: [...(n.children ?? []), ...kids.filter((c) => !ids.has(c.id))] } as Node
    }
    return n.children ? ({ ...n, children: n.children.map(walk) } as Node) : n
  }
  return walk(fresh)
}

// The column of the music pages is drawn beside the page, not in it: the page's own waiting and errors come and go
// under it, and it stays as it is from one music page to the next.
export default function ScreenPage(props: PageProps) {
  // The music library the column's Home leads to; '' on any other page.
  const [music, setMusic] = useState('')
  return <>{music && !props.place ? <MusicSide library={music} /> : null}<Page {...props} onMusic={setMusic} /></>
}

function Page({ page, params, place, onMusic }: PageProps & { onMusic: (library: string) => void }) {
  const device = useDevice()
  const tv = useTvMode()
  const { user, libraries } = useHost()
  const remote = useRemote()
  const navigate = useNavigate()
  const loc = useLocation()
  const placeRef = useRef(place)
  placeRef.current = place
  // Going anywhere else from a layer closes it.
  // From a page inside Settings, another of its pages stays there.
  const inSettings = useInSettings()
  const here = useRef(loc.pathname)
  here.current = loc.pathname
  const nav = useCallback((to: string) => { placeRef.current?.close(); void navigate(inSettings ? keptInside(to, here.current) : to) }, [navigate, inSettings])
  const me = useMe()
  const { list: allLibraries, reload: reloadLibraries } = useContext(AppLibraries)
  const back = useCallback(() => { if (placeRef.current) placeRef.current.back(); else void navigate(-1) }, [navigate])
  const [layer, setLayer] = useState('')
  const [sets, setSets] = useState<{ n: number; values: Record<string, unknown> }>({ n: 0, values: {} })
  const give = useCallback((values: Record<string, unknown>) => {
    setDoc((was) => was && { ...was, root: setControls(was.root, values) })
    setSets((s) => ({ n: s.n + 1, values }))
  }, [])
  const closeLayer = useCallback(() => setLayer(''), [])
  const { http } = useSession()
  const key = JSON.stringify(params)
  const [doc, setDoc] = useState<Document | null>(() => kept(page, device, params))
  // Which address `doc` answers: after going somewhere, the last page stays drawn until the next one has arrived.
  const [drawnFor, setDrawnFor] = useState(() => doc ? page + key : '')
  const [problem, setProblem] = useState<Problem | null>(null)
  const [busy, setBusy] = useState<Set<string>>(() => new Set())
  const [failed, setFailed] = useState<Set<string>>(() => new Set())
  const [n, setN] = useState(0)
  const [errors, setErrors] = useState<Record<string, string>>({})
  const [failure, setFailure] = useState<Failure | null>(null)
  const [asking, setAsking] = useState<{ a: Action; from?: View; done: (ok: boolean) => void } | null>(null)
  const [byHand, setByHand] = useState<string | null>(null)
  // The search page: where the best result stands, and whether anything of the app's own was found.
  const [underBox, setUnderBox] = useState<HTMLElement | null>(null)
  const [beforeAsk, setBeforeAsk] = useState<HTMLElement | null>(null)
  const [extras, setExtras] = useState(false)
  const [sending, setSending] = useState<{ name: string; part: number; stop: () => void } | null>(null)
  const running = useRef(false)
  // The app's dialog over the page, and what had focus when it opened (the Manage button, or a button of the page).
  const [opened, setOpened] = useState<Opened | null>(null)
  const opener = useRef<HTMLElement | null>(null)
  // The library whose titles can be chosen: a video library, for anyone who has lists of their own.
  const pickLibrary = !place && page === 'library' && me && maySave(me)
    ? allLibraries?.find((l) => String(l.id) === params.library && VIDEO_LIBRARIES.includes(l.kind)) : undefined
  const picks = useMemo(() => new Selection(), [pickLibrary?.id]) // eslint-disable-line react-hooks/exhaustive-deps
  // Titles are chosen among all of the library's: shelves are turned to that view.
  const startRef = useRef<() => void>(() => {})
  const startPicking = useCallback(() => startRef.current(), [])
  const openDialog = useCallback((what: ManageKey, id: string, name = '', kind?: string) => {
    if (what === 'bulk') { startPicking(); return }
    opener.current = document.activeElement instanceof HTMLElement ? document.activeElement : null
    setOpened({ what, id, name, kind })
  }, [startPicking])
  const closeDialog = useCallback(() => {
    setOpened(null)
    const back = opener.current
    requestAnimationFrame(() => { if (back?.isConnected) back.focus({ preventScroll: true }) })
  }, [])
  const reread = useCallback(() => setN((x) => x + 1), [])
  const query = useCallback((q: Record<string, string>) => {
    if (placeRef.current) placeRef.current.change(q)
    else void navigate(withQuery(loc.pathname, loc.search, q), { replace: true })
  }, [navigate, loc.pathname, loc.search])
  const title = doc?.page.title
  useEffect(() => { if (title) placeRef.current?.title(title) }, [title])
  const docRef = useRef(doc)
  docRef.current = doc
  // What is drawn: for an administrator, Home's libraries end in a tile that adds one.
  const adds = !place && page === 'home' && me?.role === 'admin'
  const drawn = useMemo(() => (doc && adds ? withAddLibrary(doc) : doc), [doc, adds])
  useFramePage(place ? undefined : doc, said)

  useEffect(() => onChange(() => setN((x) => x + 1)), [])
  useEffect(() => {
    const stop = new AbortController()
    // A page seen before is drawn at once as it was, and brought up to date when the answer comes.
    const was = drawnFor === page + key ? null : kept(page, device, params)
    if (was) { setDoc(was); setDrawnFor(page + key) }
    fetchPage(page, device, params, { signal: stop.signal }).then((d) => { setDoc(d); setDrawnFor(page + key); setProblem(null) }, (e) => {
      if (stop.signal.aborted) return
      const found = problemOf(e)
      // What is gone (a title taken out of its library), or turned off for this person, isn't left standing.
      if (found.status === 404 || found.status === 403) setDoc(null)
      setProblem(found)
    })
    return () => stop.abort()
  }, [page, key, device, n]) // eslint-disable-line react-hooks/exhaustive-deps

  // While a scan adds and takes titles, an open library keeps up, without the scroll position or the focus moving.
  const scanned = useRef<{ timer: number; stop?: AbortController }>({ timer: 0 })
  useEffect(() => {
    const pending = scanned.current
    return () => { window.clearTimeout(pending.timer); pending.timer = 0; pending.stop?.abort() }
  }, [page, key, device])
  // Reads the page again, keeping what was scrolled to, after `ms`.
  const keepUp = useCallback((ms: number) => {
    const pending = scanned.current
    if (page !== 'library' || pending.timer) return
    pending.timer = window.setTimeout(() => {
      pending.timer = 0
      pending.stop?.abort()
      const stop = pending.stop = new AbortController()
      fetchPage(page, device, params, { signal: stop.signal }).then((fresh) => {
        if (stop.signal.aborted) return
        const at = document.activeElement
        setDoc((was) => {
          if (!was || was.page.id !== fresh.page.id) return was
          const next = { ...fresh, root: keepLoaded(was.root, fresh.root) }
          remember(page, device, params, next)
          return next
        })
        // A card that moved in the order can lose the focus on the way.
        requestAnimationFrame(() => { if (document.activeElement === document.body && at instanceof HTMLElement && at.isConnected) at.focus({ preventScroll: true }) })
      // What is drawn stays; the next change asks again.
      }, () => {})
    }, ms)
  }, [page, key, device]) // eslint-disable-line react-hooks/exhaustive-deps
  useChanges(['items'], () => keepUp(SCAN_REREAD_MS))
  const picksChanged = useCallback(() => keepUp(200), [keepUp])
  startRef.current = () => { picks.start(); if (!picks.order.length) query({ tab: 'titles' }) }
  const patchCards = useCallback((ids: string[], how: 'gone' | boolean) => {
    let was: Document | null = null
    setDoc((d) => { was = d; return d && { ...d, root: cardsChanged(d.root, new Set(ids), how) } })
    keepUp(200)
    return () => { setDoc((d) => (was && d?.page.id === was.page.id ? was : d)); keepUp(200) }
  }, [keepUp])

  useEffect(() => { setOpened(null); setProblem(null) }, [page, key])
  // While the server can't be reached it is asked again every five seconds, and at once when the network is back.
  const unreachable = !!problem && problem.status === 0 && !problem.older
  useEffect(() => {
    if (!problem || !unreachable) return
    const timer = window.setTimeout(reread, 5000)
    window.addEventListener('online', reread)
    return () => { window.clearTimeout(timer); window.removeEventListener('online', reread) }
  }, [problem, unreachable, reread])

  // A photo has no page of the server's worth showing: the app's viewer is it.
  const header = doc ? firstOf(doc.root, 'DetailHeader')?.props as { itemId?: string; kind?: string } | undefined : undefined
  // Whether this is a music page: a music library's, or an album's, artist's or playlist's. Not known yet keeps what
  // was there, so the column doesn't go and come back between two of them. A playlist's page is a collection's, which
  // says nothing of music: its first title does. An empty one leaves the column as it was.
  const musicHome = allLibraries?.find((l) => l.kind === 'music')?.id
  const collection = place ? '' : params.collection ?? ''
  const [holds, setHolds] = useState({ collection: '', music: false })
  useEffect(() => {
    if (!collection || musicHome === undefined) return
    let on = true
    getCollection(http, collection, { limit: 1 }).then((c) => { if (on && c.items.length) setHolds({ collection, music: c.items[0].kind === 'track' }) }, () => {})
    return () => { on = false }
  }, [collection, musicHome, http])
  const musicLibrary = page === 'library' ? allLibraries?.find((l) => l.kind === 'music' && String(l.id) === params.library)?.id : undefined
  const known = collection ? holds.collection === collection : (page === 'library' ? !!allLibraries : drawnFor === page + key || !!problem)
  const musicTitle = doc?.page.kind === 'detail' && drawnFor === page + key && ['album', 'artist', 'playlist'].includes(header?.kind ?? '')
  const musicOf = musicLibrary ?? (musicTitle || (collection && holds.music) ? musicHome : undefined)
  useEffect(() => { if (known) onMusic(musicOf === undefined ? '' : String(musicOf)) }, [known, musicOf, onMusic])

  const photo = !place && doc?.page.kind === 'detail' && header?.kind === 'photo' && header.itemId && header.itemId === params.item ? header.itemId : ''
  useEffect(() => { if (photo) void navigate('/photo/' + encodeURIComponent(photo), { replace: true }) }, [photo, navigate])

  // A creator's video has a page of the app's own, and an upright one plays in its library's feed.
  const videoLibraries = !!allLibraries?.some((l) => videoKind(l.kind))
  const titleId = !place && videoLibraries && doc?.page.kind === 'detail' && header?.itemId && header.itemId === params.item ? header.itemId : ''
  useEffect(() => {
    if (!titleId) return
    let on = true
    getItem(http, titleId).then((i) => {
      const kind = videoKind(i.libraryKind ?? allLibraries?.find((l) => l.id === i.libraryId)?.kind)
      if (!on || !kind || i.kind === 'show') return
      void navigate(kind === 'shorts' ? `/library/${encodeURIComponent(i.libraryId)}?v=${encodeURIComponent(i.id)}` : videoPath(i.id), { replace: true })
    }, () => {})
    return () => { on = false }
  }, [titleId, http, navigate]) // eslint-disable-line react-hooks/exhaustive-deps

  // A book or comic opens its reader at once. Not when the address was put there (the reader closing with nothing to go
  // back to), nor when it asks for the title's page (?edit=, ?details=).
  const arrived = useNavigationType()
  const asked = /[?&](edit|details)=/.test(loc.search)
  const bookId = !place && !asked && arrived !== 'REPLACE' && doc?.page.kind === 'detail' && (header?.kind === 'book' || header?.kind === 'comic') && header.itemId === params.item ? header.itemId ?? '' : ''
  useEffect(() => {
    if (!bookId) return
    let on = true
    // One that can't be opened keeps its page.
    openBook(http, bookId, true).then((to) => { if (on && to) void navigate(to, { replace: true }) }, () => {})
    return () => { on = false }
  }, [bookId, http, navigate])

  // A link with ?edit= (coming back from picking a time in the player) opens the editor, and the address loses it.
  const wantsEdit = !place && doc?.page.kind === 'detail' && new URLSearchParams(loc.search).has('edit')
  useEffect(() => {
    if (!wantsEdit || !doc) return
    const about = aboutPage(doc.page, header, libraries)
    if (about?.page !== 'title') return
    if (mayManage(me)) openDialog(isMusic(about) ? 'musicEdit' : 'edit', about.id, '', about.kind)
    void navigate(withQuery(loc.pathname, loc.search, { edit: '' }), { replace: true })
  }, [wantsEdit, doc, libraries]) // eslint-disable-line react-hooks/exhaustive-deps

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
        const next = { ...was, root: replaceNode(was.root, sectionId, (node) => {
          // Titles a scan added since the last page push others onto this one: those drawn already aren't added again.
          const drawnIds = new Set(replace || answer.replace ? [] : node.children?.map((c) => c.id))
          const jumped = jumpedOf(node)
          const cursor = Number(new URLSearchParams(from.split('?')[1]).get('cursor') ?? NaN)
          if (jumped && !replace && !answer.replace && cursor < jumped.at) return prependItems(node, answer, cursor)
          return applyItems(node, { ...answer, items: answer.items?.filter((c) => !drawnIds.has(c.id)), replace: replace || answer.replace }, from)
        }) }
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
    if (!a.op || running.current) return false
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
    if (reply.kind === 'newer') { toast(t('This needs a newer server.'), { tone: 'warn' }); return false }
    // A command the server says needs the password (WM4062) asks for it in the dialog, then runs again with it.
    if (reply.kind === 'failed' && reply.failure.code === 'WM4062' && !given.confirm) return new Promise<boolean>((done) => setAsking({ a: { ...a, reauth: me?.twoFactor ? 'passwordAndCode' : 'password' }, from, done }))
    if (reply.kind === 'failed') { setFailure(reply.failure); return false }
    setErrors({})
    for (const step of stepsOf(reply.answer)) {
      switch (step.do) {
        // Answered: what was typed stays, with what is wrong beside it.
        case 'errors': setErrors(step.errors); return true
        case 'set': if (placeRef.current) placeRef.current.set(step.values); else give(step.values); break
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
        // queue.play's answer: the music player plays what is queued (playing the named title would queue it alone).
        case 'go': if (playsQueue(a, step.action)) playQueued(nav); else actRef.current(step.action); break
        case 'close': if (placeRef.current) placeRef.current.close(); else back(); break
        case 'message': toast(step.text, { tone: TONE[step.tone] }); break
      }
    }
    return true
  }, [http, page, back, give, device, key, me, nav]) // eslint-disable-line react-hooks/exhaustive-deps

  // An action with a file: it is asked for and sent, showing how far it has got, and its command then runs with its ID.
  const begin = useCallback(async (a: Action, from: View | undefined, given: Given = {}) => {
    const step = plan(a)
    if (step.do !== 'upload') return run(a, from, given)
    const file = await pickFile(step.accept)
    if (!file) return false
    setFailure(null)
    if (step.maxMb && file.size > step.maxMb * 1024 * 1024) { setFailure({ status: 413, title: t('That file is too large.'), detail: t('It can be at most {size} MB.', { size: step.maxMb }) }); return false }
    const stop = new AbortController()
    setSending({ name: file.name, part: 0, stop: () => stop.abort() })
    try {
      const upload = await sendUpload(page, step.name, file, { signal: stop.signal, progress: (part) => setSending((s) => s && { ...s, part }) })
      return await run(a, from, { ...given, upload })
    } catch (e) {
      if (stop.signal.aborted) return false
      const reply = e instanceof Failed ? readReply(e.status, { detail: e.message || undefined, fix: e.fix, code: e.code }) : readReply(0, {})
      if (reply.kind === 'failed') setFailure(reply.failure)
      else toast(t('This needs a newer server.'), { tone: 'warn' })
      return false
    } finally { setSending(null) }
  }, [run, page])

  // A book its module refuses (a locked PDF): said under the title's actions, where Read was pressed.
  const [refused, setRefused] = useState<{ why: Refusal; under: Element | null } | null>(null)
  useEffect(() => setRefused(null), [loc.key])
  const notOpened = useCallback((e: unknown) => {
    const said = refusalOf(e)
    if (said) setRefused({ why: said, under: document.querySelector('.content > .sdui [data-sdui-manage]') })
    else toast(why(e), { tone: 'danger' })
  }, [])

  const play = useCallback((item: string, resume: boolean, kind?: string) => {
    setRefused(null)
    playerSoon(http, kind)
    void playFor(http, item, resume, kind, libraries).then(
      (to) => { if (to) nav(to); else toast(t('No installed module can open this book.'), { tone: 'warn' }) },
      notOpened,
    )
  }, [http, libraries, nav, notOpened])

  // On a title's page Play is the likely next thing: what it needs is fetched while they look.
  const likely = place ? '' : playsOf((header as { actions?: Parameters<typeof playsOf>[0] } | undefined)?.actions)
  const likelyKind = header?.kind
  useEffect(() => {
    if (!likely) return
    return playerWhenIdle(() => { playerSoon(http, likelyKind); playSoon(http, likely) })
  }, [http, likely, likelyKind])

  const actRef = useRef<Handlers['act']>(() => {})
  const moreRef = useRef(more)
  moreRef.current = more
  const act = useCallback<Handlers['act']>((a, from) => {
    // Try again on a section that couldn't load: asked for again as the rest of its items are.
    if (a?.type === 'command' && a.op === 'section.retry') {
      const { node, url } = (a.params || {}) as { node?: string; url?: string }
      if (node) moreRef.current(node, url)
      return
    }
    const step = plan(a)
    // Queued from an album's, artist's or show's own header: all of it, where the button names only one title of it.
    const header = from?.type === 'DetailHeader' ? from.node.props as { itemId?: string; kind?: string } | undefined : undefined
    if ((a?.op === 'queue.add' || a?.op === 'queue.next') && header?.itemId && WHOLE.includes(header.kind ?? '')) {
      const at = a.op === 'queue.next' ? 'next' : 'end', all = header.itemId
      void onQueue(http, (q) => addToQueue(http, { items: [all], at }, q)).then(() => toast(at === 'next' ? t('Plays next') : t('Added to the queue'), { tone: 'ok' }), (e) => toast(why(e), { tone: 'danger' }))
      return
    }
    // Remote control of another device is a page here, not the administrators' switches for it.
    if (a?.type === 'native' && a.to === 'remote') { nav('/remote'); return }
    // Every command the server runs goes to it by its op (a module's as <module>:<name>); only the page's own (a tab, a
    // refresh) stay here.
    if (a && (step.do === 'command' || step.do === 'upload')) {
      if (asksFirst(a)) return new Promise<boolean>((done) => setAsking({ a, from, done }))
      return begin(a, from)
    }
    if (step.do === 'tab') { query({ tab: step.tab }); return }
    if (step.do === 'copy') { void copyText(step.text).then((ok) => { if (ok) toast(t('Copied'), { tone: 'ok' }); else setByHand(step.text) }); return }
    if (step.do === 'download') { saveFile(step.url, step.filename); return }
    // An address the web answers with a page of its own is never drawn as the server's, in a layer either.
    if ((step.do === 'go' || step.do === 'layer') && ownAddress(step.to) !== step.to) { nav(ownAddress(step.to)); return }
    if (step.do === 'layer') { if (placeRef.current) placeRef.current.layer(step.to); else setLayer(step.to); return }
    if (step.do === 'go' || step.do === 'back' || step.do === 'open') {
      actOn(a, { go: (to) => nav(to), back, open: (url) => window.open(url, '_blank', 'noopener,noreferrer') })
      return
    }
    if (step.do === 'refresh') { setN((x) => x + 1); return }
    // The app's page for an audiobook or photo, a module's player view when one claims the item's kind (a game), else
    // the app's own player (views/catalog.ts). The action may say the kind (params.kind), or the page does.
    if (step.do === 'play') {
      const about = docRef.current && firstOf(docRef.current.root, 'DetailHeader')?.props as { itemId?: string; kind?: string } | undefined
      const kind = typeof a?.params?.kind === 'string' ? a.params.kind : about && about.itemId === step.item ? about.kind : undefined
      // One file of a title with several, picked by hand: the player, told which.
      if (step.version) { playerSoon(http, kind); nav(playPath(step.item, { resume: step.resume, version: step.version })); return }
      // A mix: the song and others like it, as one queue. When that can't be made, the song itself still plays.
      if (step.radio) {
        void getSongRadio(http, step.item).then((mix) => onQueue(http, (q) => startQueue(http, { items: mix.items.map((song) => song.id) }, q))).then(() => playQueued(nav), () => play(step.item, step.resume, kind))
        return
      }
      // A collection is played or shuffled whole by the server.
      if (step.item.startsWith('collection-')) {
        void onQueue(http, (q) => queueCollection(http, { collectionId: step.item.slice('collection-'.length), how: 'replace', ...(step.shuffle ? { shuffle: true } : {}) }, q)).then(() => playQueued(nav), (e) => toast(why(e), { tone: 'danger' })); return }
      // Shuffle of an album, artist or playlist, and all of an artist in order: the server makes the shuffled queue, and the music player plays it.
      if (step.shuffle || kind === 'artist') {
        // On an album's or artist's own page the button names its first song: the whole page's title is what is shuffled.
        const whole = about?.itemId && WHOLE.includes(about.kind ?? '') ? about.itemId : step.item
        void onQueue(http, (q) => startQueue(http, { items: [whole], ...(step.shuffle ? { shuffle: true } : {}) }, q)).then(() => playQueued(nav), () => play(step.item, step.resume, kind)); return }
      play(step.item, step.resume, kind)
      return
    }
    // A stream the server gives by address (plan checked it is this server's), in the app's own player.
    if (step.do === 'stream') { nav(streamPath(step.url, { ...(step.title ? { title: step.title } : {}), muted: step.muted })); return }
    if (step.do === 'module') { nav(modulePlayPath(step.module, { key: step.key })); return }
    if (step.do === 'screen') {
      const what = nativeScreen(step.screen, step.item || a?.item)
      switch (what.do) {
        case 'go': nav(what.to); return
        case 'share': openDialog('share', what.item); return
        case 'play': play(what.item, true); return
        case 'read': setRefused(null); void openBook(http, what.item, true).then((to) => { if (to) nav(to) }, notOpened); return
        case 'playOn':
          if (!remote.allowed) { toast(t('This profile can’t play on other devices here.'), { tone: 'warn' }); return }
          void getItem(http, what.item).then((i) => remote.open({ item: i.id, title: i.title, kind: mediaKind(i.kind) }), (e) => toast(why(e), { tone: 'danger' }))
          return
        case 'say': toast(missingWords(what.what), { tone: 'warn' }); return
      }
    }
    if (step.do === 'nothing') return
    toast(t('This needs a newer server.'), { tone: 'warn' })
  }, [nav, back, query, begin, http, play, openDialog, remote, notOpened])
  actRef.current = act

  const handlers = useMemo<Handlers>(() => ({
    act, more,
    setQuery: query,
    busy: (id) => busy.has(id), failed: (id) => failed.has(id),
    menu: () => {},
  }), [act, more, query, busy, failed])

  // On a phone a title's Manage stands under its actions (the header leaves a place for it), not over the picture.
  const [manageAt, setManageAt] = useState<Element | null>(null)
  const narrow = device.formFactor === 'phone'
  useEffect(() => { setManageAt(narrow && !place ? document.querySelector('.content > .sdui [data-sdui-manage]') : null) }, [narrow, place, doc])
  if (problem?.older) return <UpdateScreen older={problem.older} admin={!!user?.admin} />
  const home = !place && page === 'home'
  if (home && allLibraries && !allLibraries.length) return <Welcome added={() => { reloadLibraries(); reread() }} />
  if (problem && !doc) {
    if (problem.status === 404) {
      return <><h1 className="sr-only">{t('Page not found')}</h1><EmptyState title={params.show ? t('This show isn’t available') : params.item ? t('This title isn’t available') : t('This page isn’t available')}
        text={t('It may have been removed, or this profile may not be allowed to see it.')} action={<LinkButton variant="primary" to="/">{t('Back to home')}</LinkButton>} /></>
    }
    if (unreachable) {
      return <div className="empty" role="alert">
        <span className="empty-ic" aria-hidden="true"><IconInfo /></span>
        <h1 className="empty-title">{t('Can’t reach your server')}</h1>
        <p>{t('Check that WittyMediaServer is running on its computer and that this device is on the same network. This page tries again by itself every few seconds.')}</p>
        <button type="button" className="btn primary" onClick={reread}>{t('Try again')}</button>
      </div>
    }
    const what = home ? t('Home') : page === 'search' ? t('The search') : t('This page')
    return <LoadFailed what={what} why={why(problem.error)} retry={reread} />
  }
  if (photo) return <Spinner />
  if (!doc || !drawn) return <PageSkeleton page={page} />
  // The server's shuffle has no year, length or another go: the app's own card takes its place.
  const shuffle = home && !!findNode(doc.root, 'shuffle')
  // A settings page isn't arranged.
  const personal = !place && !inSettings && doc.personal?.editable && doc.personal.sections?.length ? doc.personal : null
  // A page in a layer is a follow-up form, with nothing of its own to manage.
  const about = place ? null : aboutPage(doc.page, header, libraries)
  // An audiobook the server keeps as an album: its own page has chapters, bookmarks, speed and a sleep timer, where the
  // album's has "tracks" and Shuffle.
  const book = place ? null : bookOf(doc, libraries)
  if (book) return <Navigate to={book} replace />
  const name = about?.page === 'library' ? libraries.find((l) => String(l.id) === about.id)?.name ?? '' : ''
  // A film's, a show's, an episode's: all of it is in the header's one "…" menu (TitleManage below), with no button here.
  const inMenu = about?.page === 'title' && (titleBar(about.kind) || isMusic(about))
  const manage = about && !inMenu && <><Manage key={about.page + about.id} about={about} small={narrow && about.page === 'library'} open={(what) => openDialog(what, about.id, name)} />
    <ModuleActions key={'mod' + about.page + about.id} about={{ on: about.page === 'title' ? 'item' : 'library', id: about.id, mediaKind: about.page === 'title' ? about.kind : undefined, libraryKind: about.page === 'library' ? about.kind : undefined }} /></>
  // A library's actions stand on its title's row.
  const shelved = about?.page === 'library' && SHELVED.includes(about.kind)
  // Arranging the page is one of the title row's actions on every page that shows its title; Home and a title's page
  // (a picture where the title row would be) keep it at their foot; so does a television, where it is a notice, and a phone, whose title row has room for a library's two buttons and no third.
  // Moving a page's parts takes a pointer: a television has no button for it that only says to leave.
  const customise = !tv && personal && <Customise key={page} page={page} info={personal} root={doc.root} label={home ? t('Customize home') : t('Customize this page')} changed={reread} />
  const inRow = !!customise && !home && !tv && !narrow && doc.page.kind !== 'detail'
  const tools = about?.page === 'library' ? (
    <div className="screen-title-tools">
      <LibraryViews key={about.id} library={about.id} search={loc.search} go={nav} />
      {shelved && <MoreFilters key={'more' + about.id} library={about.id} search={loc.search} go={nav} bar={((firstOf(doc.root, 'FilterBar')?.props as { fields?: BarFilter[] } | undefined)?.fields ?? []).filter((f) => !ROW_FILTERS.includes(f.id))} />}
      {about.kind === 'music' && <LinkButton size="sm" variant="ghost" icon={<IconMic />} to={AHEAD_PATH}>{t('Karaoke')}</LinkButton>}
      {inRow && customise}
      {pickLibrary && !narrow && me?.role !== 'admin' && <Button size="sm" onClick={startPicking}>{t('Select')}</Button>}
      {manage}
    </div>
  ) : !place && (page === 'collections' || params.collection) ? <div className="screen-title-tools"><CollectionTools key={params.collection} id={params.collection} onChanged={reread} go={nav} />{inRow && customise}</div>
    : inRow ? <div className="screen-title-tools">{customise}</div> : undefined
  const refusal = refused && (
    <div ref={intoView} style={ABOVE_FOOT}>
      <Notice tone="danger" title={tx(refused.why.title)} action={<>
        {/* Nothing here reads the book: whoever may add a reader is taken to where they are. */}
        {refused.why.code === 'WM4019' && me?.role === 'admin' && <LinkButton size="sm" variant="primary" to="/settings/modules?tab=browse">{t('Open the module store')}</LinkButton>}
        <button type="button" className="btn sm" onClick={() => setRefused(null)}>{t('Dismiss')}</button>
      </>}>
        {refused.why.detail && tx(refused.why.detail)}
      </Notice>
    </div>
  )
  return (
    <ControlErrors.Provider value={errors}>
      {refused?.under?.isConnected ? createPortal(refusal, refused.under) : refusal}
      {!place && <WindowTitle name={said(doc.page.title) || (firstOf(doc.root, 'DetailHeader')?.props as { title?: string } | undefined)?.title || ''} />}
      {failure && <div className="sdui-problem" role="alert">
        <strong>{failure.title}</strong>
        {failure.detail && <p>{failure.detail}</p>}
        {failure.fix && <p className="muted">{failure.fix}</p>}
      </div>}
      {about?.page !== 'library' && (manageAt ? createPortal(manage, manageAt) : manage)}
      {about && inMenu && <TitleManage key={about.kind + about.id} about={about} open={(what) => openDialog(what, about.id, name, about.page === 'title' ? about.kind : undefined)} />}
      {home && !firstOf(doc.root, 'Hero') && !saysTitle(doc.root) && <Greeting />}
      {about?.page === 'library' && about.kind === 'music' && !loc.search && <Greeting />}
      {home && !!allLibraries?.length && !emptyHome(doc.root) && <ScanningLine libraries={allLibraries.map((l) => l.id)} />}
      <ControlSets.Provider value={sets}>
        <AfterSearch.Provider value={!place && page === 'search' ? setUnderBox : null}><BeforeAsk.Provider value={!place && page === 'search' ? setBeforeAsk : null}>
        <PickContext.Provider value={pickLibrary ? picks : null}><PageView doc={drawn} device={device} handlers={handlers} headTools={tools} /></PickContext.Provider>{!shelved && shuffle && <ShufflePlace changed={doc} play={(item) => play(item, true)} />}
        </BeforeAsk.Provider></AfterSearch.Provider>
      </ControlSets.Provider>
      {home && !!allLibraries?.length && emptyHome(doc.root) && <EmptyHome libraries={allLibraries.map((l) => l.id)} />}
      {!place && page === 'search' && searched(params) && <Suspense fallback={null}><SearchExtras q={params.q.trim()} under={underBox} before={beforeAsk} found={setExtras} act={act} page={(of) => fetchPage('detail', device, of)} /></Suspense>}
      {!place && page === 'search' && !(extras && searched(params)) && noResults(doc.root, params.q) && <div className="screen-state" role="status"><EmptyState icon={<IconSearch />} title={t('No results')} text={t('Nothing matches “{words}”. Check the spelling, or try fewer or other words.', { words: (params.q ?? '').trim() })} /></div>}
      {about?.page === 'library' && me?.role === 'admin' && !loc.search && emptyLibrary(doc.root) && <CheckFolders />}
      {!place && me?.role === 'admin' && header?.kind === 'album' && header.itemId && <div className="screen-bar"><LinkButton size="sm" variant="ghost" to={'/canvas/' + encodeURIComponent(header.itemId)}>{t('Canvas')}</LinkButton></div>}
      {((customise && !inRow) || (home && me?.role === 'admin')) && <div className="screen-bar">
        {!inRow && customise}
        {home && me?.role === 'admin' && <LinkButton size="sm" variant="ghost" to="/settings/libraries">{t('Manage libraries')}</LinkButton>}
      </div>}
      {pickLibrary && <Suspense fallback={null}><SelectLayer key={pickLibrary.id} store={picks} library={String(pickLibrary.id)} search={loc.search} onChanged={picksChanged} patch={patchCards} /></Suspense>}
      {opened && <Dialogs opened={opened} close={closeDialog} onChanged={reread} />}
      {layer && <Layer to={layer} onClose={closeLayer} onSet={give} />}
      {asking && <CommandAsk action={asking.a} done={(given) => { const was = asking; setAsking(null); if (given) void begin(was.a, was.from, given).then(was.done); else was.done(false) }} />}
      {byHand !== null && <CopyByHand text={byHand} onClose={() => setByHand(null)} />}
      {sending && <div className="sdui-sending" role="status">
        <span>{t('Sending {file}', { file: sending.name })}</span>
        <progress max={1} value={sending.part} aria-label={t('Sending {file}', { file: sending.name })} />
        <button type="button" className="btn sm" onClick={sending.stop}>{t('Cancel')}</button>
      </div>}
    </ControlErrors.Provider>
  )
}

// What Manage holds on a title's page, as entries of the header's "…" menu; the words are ManageMenu.tsx's.
const MANAGE: Partial<Record<ManageKey, { label: (kind: string, home: boolean) => string; icon: ReactNode }>> = {
  save: { label: () => t('Save to collection or playlist'), icon: <IconPlus /> },
  share: { label: () => t('Share'), icon: <IconLink /> },
  extras: { label: () => t('Extras and versions'), icon: <IconStack /> },
  edit: { label: () => t('Edit details'), icon: <IconEdit /> },
  match: { label: () => t('Choose the match'), icon: <IconSearch /> },
  refresh: { label: () => t('Check for new details'), icon: <IconRefresh /> },
  artwork: { label: () => t('Artwork'), icon: <IconImage /> },
  canvas: { label: () => t('Canvas'), icon: <IconBrush /> },
  markers: { label: (kind) => (kind === 'show' ? t('Skip times') : t('Edit scenes and skips')), icon: <IconHistory /> },
  intros: { label: () => t('Find intros and credits'), icon: <IconWand /> },
  musicEdit: { label: () => t('Edit details and picture'), icon: <IconEdit /> },
  musicSongs: { label: () => t('Edit songs'), icon: <IconStack /> },
  titlefile: { label: (_, home) => (home ? t('Chapters, subtitles and languages') : t('Scenes, subtitles and languages')), icon: <IconSubs /> },
}

/** A film's, a show's or an episode's Manage and module actions, offered to its header's "…" menu
 *  (sdui/render/detailActions.ts) in Manage's own order, the modules' last. It draws only a module's own dialog. */
function TitleManage({ about, open }: { about: About; open: (what: ManageKey) => void }) {
  const { http } = useSession()
  const me = useMe()
  // As ManageMenu: only who may make a link is asked about it. Not known is may not.
  const sharing = useReload(async (): Promise<Sharing> => {
    if (!mayMakeCollection(me) || isMusic(about)) return {}
    const [choices, limits] = await Promise.all([getAppChoices(http), getMyLimits(http)])
    return { linksOn: choices.shareLinks, limits }
  })
  const keys = manageEntries(about, me, sharing.value ?? {}).flat()
  const go = useNavigate()
  const sings = useMayPrepare(http, isMusic(about))
  useEffect(() => {
    if (sings) offerTitleActions('karaoke', [{ key: 'karaoke', label: t('Get ready for karaoke'), icon: <IconMic />, onSelect: () => void prepareAhead(http, [about.id], () => go(AHEAD_PATH)) }])
    return () => offerTitleActions('karaoke', [])
  }, [http, go, sings, about.id])
  const all = useReload(() => readModuleActions(http))
  useChanges(['module'], all.reload)
  const { run, dialog } = useModuleRun(t('A module'))
  const modules = actionsFor(all.value ?? [], useModuleKind(http, { on: 'item', id: about.id, mediaKind: about.kind }, all.value ?? []), me.role)
  const now = useRef({ open, run, modules })
  now.current = { open, run, modules }
  const home = useHomeVideo(about)
  // A title that is a disc can be checked from here, by an administrator.
  const [disc, setDisc] = useState('')
  const ask = me.role === 'admin' && !isMusic(about) && about.kind !== 'show' ? about.id : ''
  useEffect(() => {
    let live = true
    if (ask) void getItem(http, ask).then((i) => { if (live && i.disc) setDisc(ask) }, () => { /* no entry */ })
    return () => { live = false }
  }, [http, ask])
  const which = keys.join(' ') + String(home) + String(disc === about.id) + '\n' + modules.map((a) => a.module + '.' + a.id + ' ' + a.label).join('\n')
  useEffect(() => {
    const list: OwnAction[] = keys.flatMap((key) => { const e = MANAGE[key]; return e ? [{ key: 'manage-' + key, label: e.label(about.kind, home), icon: e.icon, dialog: true, onSelect: () => now.current.open(key) }] : [] })
    if (disc === about.id) list.push({ key: 'check-disc', label: t('Check this disc'), icon: <IconDisc />, onSelect: () => go('/settings/diagnoser?item=' + encodeURIComponent(about.id)) })
    now.current.modules.forEach((a, n) => list.push({ key: 'module-' + a.module + '.' + a.id, label: a.label, icon: <IconPlug />, onSelect: () => { const at = now.current.modules[n]; if (at) void now.current.run(at, { item: about.id }) } }))
    offerTitleActions('manage', list)
    return () => offerTitleActions('manage', [])
  }, [which, about.id]) // eslint-disable-line react-hooks/exhaustive-deps
  return <>{dialog}</>
}

// Stable, so a notice is scrolled to when it appears and not at each draw.
const intoView = (el: HTMLElement | null) => el?.scrollIntoView({ block: 'nearest' })

/** Kinds that hold titles: the server queues or shuffles all of one from its id. */
const WHOLE = ['album', 'artist', 'show', 'season']

const TONE = { info: 'neutral', success: 'ok', warning: 'warn', error: 'danger' } as const
