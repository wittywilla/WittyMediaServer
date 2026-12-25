// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// A module's view in the app: its files in a sandboxed frame with an opaque origin (allow-scripts, never
// allow-same-origin), and the app's end of the bridge (bridge.ts) answering it with the app's own session. The frame
// holds no token: it asks, and the app makes the call as the person looking.
//
// The bridge goes over a MessagePort the app hands the frame on each load ({witty: 7}, as the SDK's bridge.js waits
// for). Only that frame's window is given the port, so nothing else on the page can speak on it, and nothing arrives
// on the window's own message events. The frame has no origin to name, so the handshake is posted to '*'.

import { readerAt } from '../read/readPlace'
import { paramsNow, useViewAddress } from '../modules/viewAddress'
import { useCallback, useEffect, useMemo, useRef, useState, type MutableRefObject } from 'react'
import { useNavigate } from 'react-router-dom'
import { t } from '../../i18n'
import { ROUTES } from '../../sdui/routes'
import { useDevice } from '../../sdui/useDevice'
import { ask } from '../../ui/Overlay'
import { toast, type ToastOptions } from '../../ui/Toast'
import { confirmed, confirmHeaders, CONFIRM_NEEDED, type Confirm } from '../modules/confirm'
import { stoppedBy, takesAction, type Action, type Stopped } from '../modules/controls'
import { usePasswordAsk } from '../modules/PasswordAsk'
import {
  getModuleSettings, getModuleStorage, listModuleStorage, putModuleStorage, removeModuleStorage, saveModuleSettings, saveProgress,
  signViewAddress, type ModuleViews, type View,
} from '../api/client.generated'
import { BASE, Failed, noteRefusal } from '../api/http'
import { playPath, streamPath } from '../player/media'
import { mediaSpec, streamSpec } from '../player/mediaSpec'
import { serverStream } from '../../sdui/routes'
import { usePlayerHostActions } from '../player/PlayerHost'
import { shownName } from '../profiles'
import { useSession } from '../session'
import { getServer } from '../api/client.generated'
import { useChanges } from '../events'
import { openViewDialog } from './open'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'
import { timeHeaders, viewLocale } from '../../i18n/formats'
import {
  badResult, BridgeError, buildHello, createBridge, fillRoute, findOperation, isBinaryType, isBytes, misfit, moduleStreamPath, pagePath, platformOf,
  themeFrom, viewPath, wholeAddress, isArrowName, isBackKeyName, readerInfo, readerOf, sizeFromRange, type Bridge, type ControlParams, type Handlers,
  type Problem, type Reading, type Theme, type ViewAnswer,
} from './bridge'

/**
 * Keys a view handed back (`key`), sent again on the page for the app's own handlers. The player-key listener of a
 * player view lets these by, so a key the view didn't want doesn't go back to it.
 */
export const handedBack = new WeakSet<Event>()

/** What the page around a frame can ask of the view. */
export type ViewControl = {
  /** The person went back: true when the view handled it (within a second), and the page stays. */
  back: () => Promise<boolean>
  /** A player's action (play, pause and the rest): true when the view handled it, 'refused' when it can't now. */
  control: (c: ControlParams) => Promise<ViewAnswer>
  /** Whether a media key's action is the view's: what it said (witty.controls), else whether it is a player view. */
  takes: (action: Action) => boolean
  /** Before closing it: asks stop (once, however often asked meanwhile), and says how it answered. */
  stop: () => Promise<Stopped>
}

// Views that have refused to stop once: asking to close again offers it.
const refused = new WeakSet<ViewControl>()

/**
 * Whether the person's close, or a link away, may go on. A view that can't stop yet keeps them where they are, with a
 * way to close it all the same (`anyway`); one that isn't answering asks them. Nobody is kept by a view.
 */
export async function mayClose(control: { readonly current: ViewControl | null }, anyway: () => void): Promise<boolean> {
  const view = control.current
  if (!view) return true
  const answer = await view.stop()
  const still = () => control.current === view
  // Gone meanwhile: there is nothing left to close.
  if (!still()) return false
  if (answer === 'close') { refused.delete(view); return true }
  const warn = (title: string) => ask({ title, body: t('Closing it now may lose what it is saving.'), confirm: t('Close anyway'), danger: true })
  if (answer === 'silent') return (await warn(t('This view isn’t answering.'))) && still()
  // A toast can't be reached from inside a dialog view: the second try asks.
  if (refused.has(view)) return (await warn(t('This view can’t close yet.'))) && still()
  refused.add(view)
  toast(t('This view can’t close yet.'), {
    tone: 'warn',
    action: { label: t('Close anyway'), run: () => { void warn(t('Close it anyway?')).then((yes) => { if (yes && still()) anyway() }) } },
  })
  return false
}

type Props = {
  module: ModuleViews
  view: View
  /** What opened the view: hello's params. */
  params: Record<string, unknown>
  /** Fills the page around it; otherwise its height is what the view asks for with resize. */
  fill?: boolean
  /** It stands in a page among other things: focus stays where it is until the person goes in. */
  placed?: boolean
  /** Escape or a remote's Back that a placed view had no use for: the person comes out of it, and the page stays. */
  onOut?: () => void
  /** An arrow a placed view had no use for: focus goes on from that side of it. */
  onArrow?: (key: string) => void
  /** How wide the page's buttons over the view's first row are (theme.headingEnd); 0 for none. */
  headingEnd?: number
  /** Whether Tab and the arrows stop at the frame itself; without it, what is around it is the stop. */
  stop?: boolean
  /** The view closed itself, with what it gives when it gives something. */
  onClose: (result: unknown) => void
  control?: MutableRefObject<ViewControl | null>
  /** What the view takes now (witty.controls): null when it has said nothing since it loaded. */
  onControls?: (actions: Action[] | null) => void
}

const seg = encodeURIComponent

// A view's files need the person's session, which the frame can't send (its requests come from an opaque origin, so
// the SameSite=Strict cookie stays behind): the frame opens a signed files address instead, made for this person, module
// and view (signViewAddress, kind files).

// What the manifest's features become: frame permissions, and pointer lock, which only the sandbox can allow.
const ALLOW: Record<string, string> = { fullscreen: 'fullscreen', gamepad: 'gamepad', autoplay: 'autoplay', 'clipboard-write': 'clipboard-write', motion: 'accelerometer; gyroscope' }
const TONE: Record<string, ToastOptions['tone']> = { info: 'neutral', success: 'ok', warning: 'warn', error: 'danger' }

/** The app's look as the bridge's tokens. Colours are made plain rgb() so the view can use them as they come. */
export function readTheme(): Theme {
  const root = document.documentElement
  const css = getComputedStyle(root)
  const probe = document.createElement('span')
  probe.hidden = true
  document.body.append(probe)
  const button = document.createElement('button')
  button.className = 'btn'
  button.hidden = true
  ;(document.querySelector('.app') ?? document.body).append(button)
  try {
    const read = (name: string) => {
      const raw = css.getPropertyValue(name).trim()
      // A look works its corners out from the theme's (calc), and its buttons can have one of their own: what is drawn counts.
      if (name === '--radius') { probe.style.borderTopLeftRadius = 'var(--r-md)'; return getComputedStyle(probe).borderTopLeftRadius }
      if (name === '--r-md') return getComputedStyle(button).borderTopLeftRadius
      if (!raw || name === '--font') return raw
      probe.style.color = ''
      probe.style.color = raw
      return probe.style.color ? getComputedStyle(probe).color : raw
    }
    const scheme = css.colorScheme || ''
    return themeFrom(read, /\blight\b/.test(scheme) && !/\bdark\b/.test(scheme) ? 'light' : 'dark')
  } finally {
    probe.remove()
    button.remove()
  }
}

/** Puts a file the view made in the person's downloads, from this document: the frame can't download anything. */
function download(name: string, type: string, data: string | ArrayBuffer | Blob) {
  const url = URL.createObjectURL(data instanceof Blob ? data : new Blob([data], { type }))
  const a = document.createElement('a')
  a.href = url
  a.download = name
  a.hidden = true
  document.body.append(a)
  a.click()
  a.remove()
  setTimeout(() => URL.revokeObjectURL(url), 10000)
}

/** A route's failure as the module or server gave it: the whole problem, for the view's WittyError. */
async function problemFrom(answer: Response): Promise<Problem> {
  const said = await answer.json().catch(() => null) as Partial<Problem> | null
  return {
    status: answer.status,
    code: typeof said?.code === 'string' ? said.code : String(answer.status),
    title: typeof said?.title === 'string' ? said.title : answer.statusText || t('The module refused'),
    ...(typeof said?.detail === 'string' ? { detail: said.detail } : {}),
    ...(typeof said?.fix === 'string' ? { fix: said.fix } : {}),
    ...(typeof said?.type === 'string' ? { type: said.type } : {}),
  }
}

export function ViewFrame({ module, view, params, fill, placed, onOut, onArrow, headingEnd = 0, stop = true, onClose, control, onControls }: Props) {
  const { http, me } = useSession()
  const nav = useNavigate()
  const device = useDevice()
  const player = usePlayerHostActions()
  const frame = useRef<HTMLIFrameElement | null>(null)
  const bridge = useRef<Bridge | null>(null)
  const port = useRef<MessagePort | null>(null)
  const [height, setHeight] = useState<number | null>(null)
  const { src, renewed, failed: unsigned } = useViewAddress(http, module, view)
  const password = usePasswordAsk(module.name || module.module)
  // Whether the view in the frame has said hello: only then is it asked anything before it is closed.
  const greeted = useRef(false)
  // Until then the frame isn't seen (a dark look would flash its white), and after a while its failure shows.
  const [ready, setReady] = useState(false)
  const [late, setLate] = useState(false)
  const [tries, setTries] = useState(0)
  const stopping = useRef<Promise<ViewAnswer> | null>(null)
  const [finishing, setFinishing] = useState(false)
  // It said it can't stop, or didn't answer: the tab isn't closed without asking. A view has no other way to say that
  // something is unsaved.
  const [stuck, setStuck] = useState(false)
  useEffect(() => {
    if (!stuck) return
    const warn = (e: BeforeUnloadEvent) => { e.preventDefault(); e.returnValue = '' }
    window.addEventListener('beforeunload', warn)
    return () => window.removeEventListener('beforeunload', warn)
  }, [stuck])
  const said = useRef<Action[] | null>(null)
  const [self] = useState<{ current: ViewControl }>(() => {
    const control = (c: ControlParams): Promise<ViewAnswer> => {
      if (c.action !== 'stop') {
        if (said.current && !said.current.includes(c.action)) return Promise.resolve(false)
        return bridge.current?.ask('control', c) ?? Promise.resolve(false)
      }
      if (stopping.current) return stopping.current
      if (!bridge.current) return Promise.resolve(false)
      // Shown only when it takes a moment.
      const show = window.setTimeout(() => setFinishing(true), 300)
      const asked = bridge.current.ask('control', c).finally(() => {
        window.clearTimeout(show)
        stopping.current = null
        setFinishing(false)
      })
      stopping.current = asked
      return asked
    }
    return {
      current: {
        back: async () => (await (bridge.current?.ask('back') ?? Promise.resolve(false))) !== false,
        control,
        takes: (action) => takesAction(said.current, live.current.module.players.some((p) => p.view === live.current.view.name), action),
        stop: async () => {
          if (!greeted.current) return 'close'
          const answer = stoppedBy(await control({ action: 'stop' }))
          setStuck(answer !== 'close')
          return answer
        },
      },
    }
  })
  // The person's settings of the module changed somewhere else (the app's settings page, another device): the view hears them.
  useChanges(['moduleSettings'], () => {
    getModuleSettings(http, live.current.module.module, { scope: 'person' }).then((r) => bridge.current?.tell('settings', { values: r.values }), () => {})
  })
  // The latest of what the handlers read, so the bridge needn't be made again as the page draws.
  const live = useRef({ module, view, params, device, me, nav, onClose, onOut, onArrow, headingEnd, onControls, player, renewed })
  live.current = { module, view, params, device, me, nav, onClose, onOut, onArrow, headingEnd, onControls, player, renewed }
  const themeNow = useCallback((): Theme => {
    const end = live.current.headingEnd
    return end ? { ...readTheme(), headingEnd: end } : readTheme()
  }, [])
  // Tells the view its look again, if it changed.
  const lookAgain = useRef(() => {})
  useEffect(() => { lookAgain.current() }, [headingEnd])

  const handlers = useMemo<Handlers>(() => {
    const id = () => live.current.module.module
    const name = () => live.current.view.name
    const sign = async (kind: 'socket' | 'media', p: { operationId: string; path?: Record<string, string | number>; query?: Record<string, string | number | boolean> }) => {
      const op = findOperation(live.current.module, p.operationId, kind)
      const signed = await signViewAddress(http, id(), name(), { kind, path: fillRoute(op.path, p.path, p.query) })
      return { url: wholeAddress(signed.url, window.location.href, kind === 'socket') }
    }
    // A reader's addresses: one page, chapter or file of the one book the view was opened for.
    const address = async (kind: 'page' | 'chapter' | 'file', item: string, path?: string) => {
      const signed = await signViewAddress(http, id(), name(), { kind, item, ...(path === undefined ? {} : { path }) })
      return wholeAddress(signed.url, window.location.href, false)
    }
    return {
      reader: () => {
        const book = readerOf(live.current.module, name(), live.current.params)
        if (!book) return null
        const at = `/items/${seg(book.item)}/reader`
        return {
          info: async () => readerInfo(await http.json<Reading>('GET', at)),
          page: async (n) => ({ url: await address('page', book.item, String(n)) }),
          chapter: async (path) => ({ url: await address('chapter', book.item, path) }),
          file: async () => {
            const url = await address('file', book.item)
            const part = await fetch(url, { headers: { Range: 'bytes=0-0' }, credentials: 'same-origin' })
            const size = sizeFromRange(part.headers.get('Content-Range'))
            if (!part.ok || size === null) throw new BridgeError({ status: part.status, code: String(part.status), title: t('The book can’t be read.') })
            return { url, size }
          },
          search: (q) => http.json<{ hits: unknown[] }>('GET', `${at}/search?q=${seg(q)}`),
          // A place in a book is kept in thousandths of a chapter or page, where playback keeps milliseconds.
          progress: (position) => { readerAt(book.item, Math.round(position * 1000)); return saveProgress(http, book.item, { positionMs: Math.round(position * 1000) }) },
          report: (p) => console[p.level](`${id()} reader: ${p.message}`, p.detail ?? ''),
        }
      },
      hello: async () => {
        const { me: who, device: d, params: opened, renewed: again } = live.current
        if (!who) throw new BridgeError({ status: 401, code: 'signed_out', title: t('Nobody is signed in') })
        greeted.current = true
        // After the answer has gone and the view has had a moment to take the look.
        setTimeout(() => setReady(true), 100)
        // Its name is a nicety: a view opens without it too.
        const server = await getServer(http).then((s) => ({ name: s.name, parts: s.nameParts.map((p) => {
          // A fixed color goes as it is, a gradient by its first; the view draws it instead of its accent.
          const color = p.color.kind === 'static' ? p.color.hex : p.color.kind === 'gradient' ? p.color.stops?.[0] : undefined
          // The whole gradient too, so a view can draw the name as the app's bar does.
          const gradient = p.color.kind === 'gradient' && p.color.stops?.length ? { stops: p.color.stops, angle: p.color.angle ?? 90 } : undefined
          return { text: p.text, ...(p.color.kind !== 'fg' && { accent: true }), ...(color && { color }), ...(gradient && { gradient }) }
        }) }), () => undefined)
        return buildHello({
          module: live.current.module, view: name(),
          // After a renewed address the view starts again: it gets the place as it is now, not as it was opened.
          params: again ? await paramsNow(http, live.current.module, name(), opened) : opened,
          person: { id: who.id, name: shownName(who), admin: who.role === 'admin' },
          device: d.formFactor, platform: platformOf(d.platform === 'desktop', navigator.userAgent), theme: themeNow(), locale: viewLocale(), server,
        })
      },
      theme: themeNow,
      // The module's own route, through the server's proxy, with the app's session. Not through http: a body may be
      // bytes, an answer may be bytes, and a failure goes to the view as the whole problem the module gave.
      call: async (p) => {
        const op = findOperation(live.current.module, p.operation, 'call')
        const headers: Record<string, string> = { Accept: 'application/json', ...timeHeaders() }
        let body: BodyInit | undefined
        if (p.body !== undefined) {
          if (op.bytesBody) {
            if (!isBytes(p.body)) throw misfit(`${op.id} takes bytes: an ArrayBuffer or a Blob`)
            headers['Content-Type'] = 'application/octet-stream'
            body = p.body
          } else {
            if (isBytes(p.body)) throw misfit(`${op.id} takes JSON, not bytes`)
            headers['Content-Type'] = 'application/json'
            body = JSON.stringify(p.body)
          }
        }
        // The password, when the route asks for it, goes in this request's headers only.
        const send = async (confirm?: Confirm): Promise<unknown> => {
          let answer: Response
          try {
            answer = await fetch(`${BASE}/modules/${seg(id())}${fillRoute(op.path, p.path, p.query)}`, {
              method: op.method.toUpperCase(), headers: confirm ? { ...headers, ...confirmHeaders(confirm) } : headers, body, credentials: 'same-origin',
            })
          } catch {
            throw new BridgeError({ status: 0, code: 'unreachable', title: t('Can’t reach your server.') })
          }
          if (!answer.ok) {
            const problem = await problemFrom(answer)
            noteRefusal(problem.status ?? answer.status, problem.code)
            throw new BridgeError(problem)
          }
          if (answer.status === 204) return null
          const type = answer.headers.get('Content-Type')
          if (isBinaryType(type)) return answer.arrayBuffer()
          if (/json/i.test(type ?? '')) return answer.json()
          return answer.text()
        }
        return confirmed(p.confirm, send, password.ask,
          (e) => e instanceof BridgeError && e.problem.code === CONFIRM_NEEDED,
          () => new BridgeError({ status: 403, code: CONFIRM_NEEDED, title: t('It needs your password.') }))
      },
      socket: (p) => sign('socket', p),
      media: async (p) => {
        if (!('stream' in p)) return sign('media', p)
        const signed = await signViewAddress(http, id(), name(), { kind: 'stream', path: moduleStreamPath(p.stream, window.location.href) })
        return { url: wholeAddress(signed.url, window.location.href, false) }
      },
      image: async (p) => {
        const picture = p.kind ?? 'poster'
        const signed = await signViewAddress(http, id(), name(), { kind: 'image', item: p.item, picture, ...(p.width && picture !== 'motion' ? { width: p.width } : {}) })
        return { url: wholeAddress(signed.url, window.location.href, false) }
      },
      navigate: (p) => {
        if ('view' in p) {
          const to = live.current.module.views.find((v) => v.name === p.view)
          if (!to) throw misfit(`The module has no view ${p.view}`)
          // A dialog opens over what is here; a page takes its place.
          if (to.display === 'dialog') void openViewDialog(id(), p.view, p.params ?? {})
          else live.current.nav(viewPath(id(), p.view, p.params))
        } else {
          // The app's own pages a view may ask for, by name: the view never gives an address.
          const own: Record<string, string> = { 'app:libraries': '/settings/libraries', 'app:modules': '/settings/modules', 'app:module': '/settings/modules/' + encodeURIComponent(id()) }
          live.current.nav(Object.hasOwn(own, String(p.page)) ? own[String(p.page)] : pagePath(p.page, p.params, ROUTES))
        }
      },
      // The app's own player. Without at it resumes where the person got to; at is seconds in (0, the start). mini plays
      // it in the corner and the person stays on the view; otherwise the player's own page opens.
      play: (p) => {
        if (p.stream !== undefined) {
          // A whole address, as the bridge gives it: played only when it is this server's, under /api/v2/.
          const at = new URL(p.stream, window.location.href)
          const url = at.origin === window.location.origin ? serverStream(at.pathname + at.search) : null
          if (!url) throw misfit('stream is an address of this server, under /api/v2/')
          if (p.mini) live.current.player.register(streamSpec(http, url))
          else live.current.nav(streamPath(url))
          return
        }
        const item = p.item ?? ''
        if (p.mini) live.current.player.register(mediaSpec(http, item, p.at === undefined ? undefined : Math.round(p.at * 1000)))
        else live.current.nav(playPath(item, p.at === undefined ? {} : { at: p.at }))
      },
      notify: (p) => toast(p.text, { tone: TONE[p.tone ?? 'info'] }),
      resize: (p) => setHeight(p.height),
      controls: (actions) => { said.current = actions; live.current.onControls?.(actions) },
      key: (name) => {
        // Escape and Back leave the view (or its dialog), as the app's Back would, without asking the view again.
        if (isBackKeyName(name)) {
          if (live.current.onOut) { setTimeout(() => live.current.onOut?.()); return }
          setTimeout(() => { const close = () => live.current.onClose(undefined); void mayClose(self, close).then((yes) => { if (yes) close() }) })
          return
        }
        if (isArrowName(name)) {
          setTimeout(() => {
            if (live.current.onArrow) live.current.onArrow(name)
            // A view over the whole window has only its bar above it.
            else if (name === 'ArrowUp') document.querySelector<HTMLElement>('.view-bar button')?.focus()
          })
          return
        }
        const again = new KeyboardEvent('keydown', { key: name, bubbles: true, cancelable: true })
        handedBack.add(again)
        setTimeout(() => document.dispatchEvent(again))
      },
      close: (p) => {
        const bad = badResult(live.current.view.gives, p.result)
        if (bad) throw misfit(bad)
        // After the answer has gone, so the view hears that its close was taken.
        setTimeout(() => live.current.onClose(p.result))
      },
      save: async (p) => {
        download(p.name, p.type, p.data)
        return { saved: true }
      },
      storageGet: async (key) => {
        try {
          return JSON.parse((await getModuleStorage(http, id(), key)).json) as unknown
        } catch (e) {
          if (e instanceof Failed && e.status === 404) return undefined
          throw e
        }
      },
      storageSet: (key, value) => putModuleStorage(http, id(), key, { json: JSON.stringify(value) }),
      storageRemove: (key) => removeModuleStorage(http, id(), key),
      storageKeys: async () => (await listModuleStorage(http, id())).keys,
      settingsGet: async () => (await getModuleSettings(http, id(), { scope: 'person' })).values,
      settingsSave: async (values) => {
        const now = (await saveModuleSettings(http, id(), { values }, { scope: 'person' })).values
        // Heard by every listener of the view, after the answer to the save.
        setTimeout(() => bridge.current?.tell('settings', { values: now }))
        return now
      },
    }
  }, [http, password.ask, self, themeNow])

  // Each load of the frame gets a port of its own: a view that loads again starts over.
  const connect = useCallback(() => {
    const win = frame.current?.contentWindow
    if (!win) return
    bridge.current?.end()
    port.current?.close()
    // A view that starts over asked for nothing.
    password.cancel()
    greeted.current = false
    setReady(false)
    said.current = null
    live.current.onControls?.(null)
    setStuck(false)
    const channel = new MessageChannel()
    const mine = channel.port1
    const b = createBridge(handlers, ({ message, transfer }) => mine.postMessage(message, transfer))
    mine.onmessage = (e) => { void b.receive(e.data) }
    bridge.current = b
    port.current = mine
    win.postMessage({ witty: 7 }, '*', [channel.port2])
    // Keys go to the view at once, so a remote or a keyboard drives it.
    if (!placed) frame.current?.focus()
  }, [handlers, password.cancel, placed])

  useEffect(() => () => {
    live.current.onControls?.(null)
    bridge.current?.end()
    port.current?.close()
    bridge.current = null
    port.current = null
  }, [])

  useEffect(() => {
    if (!control) return
    control.current = self.current
    return () => { control.current = null }
  }, [control, self])

  // Told to the view: the look when it changes, and whether the page is seen.
  useEffect(() => {
    let last = JSON.stringify(themeNow())
    let timer = 0
    const check = () => {
      window.clearTimeout(timer)
      timer = window.setTimeout(() => {
        const theme = themeNow()
        const now = JSON.stringify(theme)
        if (now === last) return
        last = now
        bridge.current?.tell('theme.changed', theme as unknown as Record<string, unknown>)
      }, 50)
    }
    lookAgain.current = check
    const watch = new MutationObserver(check)
    watch.observe(document.documentElement, { attributes: true })
    watch.observe(document.head, { childList: true, subtree: true, characterData: true })
    const scheme = window.matchMedia('(prefers-color-scheme: dark)')
    scheme.addEventListener('change', check)
    const seen = () => bridge.current?.tell('visibility', { visible: !document.hidden })
    document.addEventListener('visibilitychange', seen)
    return () => {
      window.clearTimeout(timer)
      watch.disconnect()
      lookAgain.current = () => {}
      scheme.removeEventListener('change', check)
      document.removeEventListener('visibilitychange', seen)
    }
  }, [themeNow])

  useEffect(() => {
    setLate(false)
    if (ready || !src) return
    // Longer than the view's own wait for the app (10 s).
    const timer = window.setTimeout(() => setLate(true), 12000)
    return () => window.clearTimeout(timer)
  }, [ready, src, tries])

  const features = view.features ?? []
  const sandbox = ['allow-scripts', features.includes('pointer-lock') && 'allow-pointer-lock'].filter(Boolean).join(' ')
  const allow = features.map((f) => ALLOW[f]).filter(Boolean).join('; ')
  const title = t('{view}, from {module}', { view: view.title || view.name, module: module.name || module.module })
  if (unsigned) return <LoadFailed what={title} why={why(unsigned)} />
  if (!src) return <Spinner />
  // A tab stop of its own, so a dialog's held focus can reach it (a11y.tsx counts only what has one).
  return (
    <>
    <div role="status">{finishing && <p className="muted">{t('Finishing…')}</p>}</div>
    {!ready && (late
      ? <LoadFailed what={title} why={t('This view isn’t answering.')} retry={() => setTries((n) => n + 1)} />
      : <div className="view-waiting"><Spinner /></div>)}
    <iframe
      key={tries}
      ref={frame}
      className={'view-frame' + (fill ? ' fill' : '')}
      src={src}
      sandbox={sandbox}
      data-own-pad={features.includes('gamepad') || undefined}
      allow={allow || undefined}
      allowFullScreen={features.includes('fullscreen') || undefined}
      referrerPolicy="no-referrer"
      title={title}
      onLoad={connect}
      tabIndex={stop ? 0 : -1}
      style={{ ...(!fill && height !== null ? { height } : {}), ...(ready ? {} : { opacity: 0 }) }}
    />
    {password.dialog}
    </>
  )
}
