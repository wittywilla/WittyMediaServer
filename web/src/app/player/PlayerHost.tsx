// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The one player of the app, kept mounted across pages. On the player's own page it is full screen; anywhere else it is
// docked as a small bar in the corner, and it is the SAME element throughout: it sits at a fixed place in the tree,
// after the page, so a page change never remounts it (a remount would end what it is playing). Players are not known
// here: a page hands over what to draw (register) and the host draws it, full or docked.
import { createContext, useCallback, useContext, useEffect, useMemo, useReducer, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'
import { useLocation, useNavigate } from 'react-router-dom'
import { t } from '../../i18n'
import { setPlayerLayer } from '../audio/handle'
import { heldKey, hostReducer, idle, type Held } from './state'

/** What a player is told when it is drawn: whether it is the small bar, and how to change that. */
export type PlayerView = {
  docked: boolean
  /** Back to the app: playback carries on in the corner. */
  dock: () => void
  /** Full screen again, on the player's own page. */
  expand: () => void
  /** Stop, and take it away. */
  close: () => void
  /** Another page of the app plays this title: go there, in place of the player's own page, and let go of this player. */
  handOver: (to: string) => void
}

export type PlayerSpec = Held & {
  /** Draws the player. The host calls it again as the player is docked or expanded, and whenever the page registers anew. */
  render: (view: PlayerView) => ReactNode
}

export type PlayerHostActions = {
  /** Hold a player (kept if it is the same one, replacing the one held if not). Safe to call on every render of the page. */
  register: (spec: PlayerSpec) => void
  dock: () => void
  expand: () => void
  close: () => void
  handOver: (to: string) => void
  /** A page's own place for the picture (a guide's preview): while there is one, a docked video plays there. */
  place: (el: HTMLElement | null) => void
}

/** What the app can read of the host. */
export type PlayerHostState = { kind: string; id: string; docked: boolean } | null

const noop = () => {}
const ActionsContext = createContext<PlayerHostActions>({ register: noop, dock: noop, expand: noop, close: noop, handOver: noop, place: noop })
const PlacedContext = createContext(false)
const StateContext = createContext<PlayerHostState>(null)
const RunningContext = createContext(false)

/** The host's actions alone: a page that registers a player uses these, and is not drawn again as the host changes. */
export const usePlayerHostActions = () => useContext(ActionsContext)
/** Whether sound or picture is running in the held player: false while it is paused, ended or not yet started. */
export const usePlayerRunning = () => useContext(RunningContext)
/** Whether the held player's picture is in a page's own place. */
export const usePlayerPlaced = () => useContext(PlacedContext)
/** Actions and state: what is playing, and whether it is docked. */
export function usePlayerHost(): PlayerHostActions & { playing: PlayerHostState } {
  const actions = useContext(ActionsContext)
  const playing = useContext(StateContext)
  return useMemo(() => ({ ...actions, playing }), [actions, playing])
}

export function PlayerHost({ children }: { children: ReactNode }) {
  const here = useLocation().pathname
  const navigate = useNavigate()
  const [state, dispatch] = useReducer(hostReducer, here, idle)
  const [, redraw] = useReducer((n: number) => n + 1, 0)
  // Latest values for the stable actions below.
  const live = useRef({ navigate, state, here })
  live.current = { navigate, state, here }
  const render = useRef<PlayerSpec['render'] | null>(null)

  // The player that gave its title over is let go once the page has changed: before that, its own page would only hand
  // it over again.
  const given = useRef<string | undefined>(undefined)
  // The page of a player that was stopped: until it is left, drawing it again mustn't start the player anew.
  const stopped = useRef<string | undefined>(undefined)
  useEffect(() => {
    dispatch({ type: 'route', path: here, drop: given.current })
    given.current = undefined
    stopped.current = undefined
  }, [here])

  const [spot, setSpot] = useState<HTMLElement | null>(null)

  const actions = useMemo<PlayerHostActions>(() => {
    // Back to where the viewer came from when that is inside the app, else home.
    const leave = () => { if ((window.history.state?.idx ?? 0) > 0) live.current.navigate(-1); else live.current.navigate('/', { replace: true }) }
    return {
      place: setSpot,
      register: ({ render: draw, ...held }) => {
        if (stopped.current === live.current.here) return
        render.current = draw
        dispatch({ type: 'register', held, path: live.current.here })
        redraw() // the page's latest settings reach the player even when it is the same one
      },
      dock: () => { if (live.current.state.held && !live.current.state.docked) leave() },
      expand: () => {
        const { held, docked } = live.current.state
        if (!held || !docked) return
        dispatch({ type: 'expand' })
        live.current.navigate(held.to)
      },
      close: () => {
        const { held, docked } = live.current.state
        if (!held) return
        render.current = null
        dispatch({ type: 'close' })
        if (!docked) { stopped.current = live.current.here; leave() }
      },
      handOver: (to) => {
        const { held, docked } = live.current.state
        if (!held) return
        given.current = heldKey(held)
        // From the corner the page underneath is someone's own, so it stays in the history.
        live.current.navigate(to, { replace: !docked })
      },
    }
  }, [])

  const view = useMemo<PlayerView>(() => ({ docked: state.docked, dock: actions.dock, expand: actions.expand, close: actions.close, handOver: actions.handOver }), [state.docked, actions])
  const playing = useMemo<PlayerHostState>(() => (state.held ? { kind: state.held.kind, id: state.held.id, docked: state.docked } : null), [state.held, state.docked])

  // Media events don't bubble, so they are heard on the way down. Looked at again when the player changes: an element
  // taken out of the page says nothing here.
  const [layer, setLayer] = useState<HTMLDivElement | null>(null)
  const takeLayer = useCallback((el: HTMLDivElement | null) => { setPlayerLayer(el); setLayer(el) }, [])
  const [running, setRunning] = useState(false)
  const mounted = state.held ? heldKey(state.held) : ''
  useEffect(() => {
    if (!layer) { setRunning(false); return }
    const look = () => setRunning(Array.from(layer.querySelectorAll<HTMLMediaElement>('video, audio')).some((m) => !m.paused && !m.ended))
    const events = ['play', 'pause', 'ended', 'emptied']
    events.forEach((e) => layer.addEventListener(e, look, true))
    look()
    return () => events.forEach((e) => layer.removeEventListener(e, look, true))
  }, [layer, mounted])

  // A docked video goes to the page's place for it, and follows that place: the same element, so nothing starts again.
  const [placed, setPlaced] = useState(false)
  useEffect(() => {
    if (!layer || !spot || !state.docked) { setPlaced(false); return }
    const draw = () => {
      const on = !!layer.querySelector('.ap-docked:not(.ap-sound) .ap-video')
      layer.toggleAttribute('data-placed', on)
      setPlaced(on)
      if (!on) return
      const r = spot.getBoundingClientRect()
      for (const [k, v] of [['x', r.left], ['y', r.top], ['w', r.width], ['h', r.height]] as const) layer.style.setProperty('--place-' + k, v + 'px')
    }
    const sized = new ResizeObserver(draw)
    sized.observe(spot)
    sized.observe(document.body)
    const changed = new MutationObserver(draw)
    changed.observe(layer, { subtree: true, childList: true, attributes: true, attributeFilter: ['class'] })
    window.addEventListener('scroll', draw, true)
    window.addEventListener('resize', draw)
    spot.addEventListener('transitionend', draw)
    draw()
    return () => { sized.disconnect(); changed.disconnect(); window.removeEventListener('scroll', draw, true); window.removeEventListener('resize', draw); spot.removeEventListener('transitionend', draw); layer.removeAttribute('data-placed') }
  }, [layer, spot, state.docked, mounted])

  // The docked bar is a landmark: Escape from inside it hands the keys back to the page.
  const escape = (e: KeyboardEvent) => {
    if (e.key !== 'Escape' || !state.docked || e.defaultPrevented) return
    e.stopPropagation()
    document.getElementById('main')?.focus({ preventScroll: true })
  }

  return (
    <ActionsContext.Provider value={actions}>
      <StateContext.Provider value={playing}>
        <RunningContext.Provider value={running}>
        <PlacedContext.Provider value={placed}>
        {children}
        </PlacedContext.Provider>
        </RunningContext.Provider>
        {state.held && render.current && (
          <div ref={takeLayer} className="player-host" role={state.docked ? 'region' : undefined} aria-label={state.docked ? t('Mini player') : undefined} onKeyDown={escape}>
            <Slot key={heldKey(state.held)}>{render.current(view)}</Slot>
          </div>
        )}
      </StateContext.Provider>
    </ActionsContext.Provider>
  )
}

// The player's place in the tree is this one component under a key: the page around it changes, this does not.
function Slot({ children }: { children: ReactNode }) { return <>{children}</> }
