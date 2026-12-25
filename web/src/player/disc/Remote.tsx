// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { createContext, useContext, useEffect, useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { t, tk, tx } from '../../i18n'
import { IconClose, IconContrast, IconDown, IconEject, IconFf, IconLeft, IconNext, IconPause, IconPlay, IconPrev, IconRew, IconRight, IconStop, IconUp } from '../../icons'
import { COLOUR_KEYS, keyLabel, kindLabel, remoteLabel, type RemoteForm, type RemoteKey } from '../remoteKeys'
import { useFloatPlace } from '../../app/player/bar/useFloatPlace'
import { tapFelt } from '../../ui/haptic'
import { isBack } from './hooks'
// The remote's own styles: it draws in the disc player and in the video player alike (everything is under .dp-remote).
import './disc.css'

// The on-screen remote of a disc player, as a sheet (on a phone, a television, over the mini player) or as a strip above
// or below the timeline. Which keys work for what is playing is in ../remoteKeys.ts.
export type { RemoteKey }

type Props = {
  onKey: (k: RemoteKey) => void
  enabled: (k: RemoteKey) => boolean
  onClose: () => void
  label?: string
  /** Why the menu keys are greyed out, when they are. */
  note?: string
  /** Why one greyed key does nothing, in English (shown through tx()), or '' when there is no line for it. */
  why?: (k: RemoteKey) => string
}

const COLOUR_NAMES: Record<string, string> = { red: tk('Red'), green: tk('Green'), yellow: tk('Yellow'), blue: tk('Blue') }
const ejectTip = (form: RemoteForm) => (form.startsWith('dvd') ? t('Eject the DVD') : form.startsWith('bluray') ? t('Eject the Blu-ray') : t('Stop and close'))

const KeyCtx = createContext<{ enabled: (k: RemoteKey) => boolean; press: (k: RemoteKey) => void; pressed: RemoteKey | null; why?: (k: RemoteKey) => string; say: (reason: string) => void }>({ enabled: () => true, press: () => {}, pressed: null, say: () => {} })

// Keys are module-level components, so a re-render keeps the same DOM buttons: focus, hover and keyboard navigation
// survive the player's frequent updates.
function Key({ k, children, cls = '', title }: { k: RemoteKey; children: React.ReactNode; cls?: string; title: string }) {
  const { enabled, press, pressed, why, say } = useContext(KeyCtx)
  const off = !enabled(k)
  // A greyed key says why it does nothing, where there is a line for it: to a screen reader, and in the remote's note
  // line while it has the focus or after a press. Such a key stays in reach of the keyboard and of a finger
  // (aria-disabled, and a press does nothing); one with no line is disabled as before.
  const reason = off && why ? tx(why(k)) : ''
  return (
    <button type="button" className={'rk ' + cls + (pressed === k ? ' down' : '')} disabled={off && !reason} aria-disabled={reason ? true : undefined} title={reason || title} aria-label={title} aria-description={reason || undefined}
      onFocus={reason ? () => say(reason) : undefined} onBlur={reason ? () => say('') : undefined}
      onClick={(e) => { e.stopPropagation(); if (reason) say(reason); else { say(''); press(k) } }}>
      {children}
    </button>
  )
}

function Colours() {
  return (
    <div className="remote-colours">
      {COLOUR_KEYS.map((c, i) => <Key key={c} k={c} cls={'colour key-' + c} title={t('{colour} (F{n})', { colour: tx(COLOUR_NAMES[c]), n: i + 1 })}><span aria-hidden="true" /></Key>)}
    </div>
  )
}

/** The remote as a sheet along the bottom. Every key is on it: the first page has the menus, arrows, tracks and playback, the second the digits and colours. */
export function RemoteSheet({ onKey, enabled, onClose, form = 'dvd', note, why, docked = false }: Omit<Props, 'label'> & { form?: RemoteForm; docked?: boolean }) {
  const [page, setPage] = useState<'keys' | 'numbers'>('keys')
  const [pressed, setPressed] = useState<RemoteKey | null>(null)
  // The reason of the greyed key that has the focus or was pressed last: it takes the note line's place.
  const [said, setSaid] = useState('')
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined)
  useEffect(() => () => clearTimeout(timer.current), [])
  const press = (k: RemoteKey) => { tapFelt(); setPressed(k); clearTimeout(timer.current); timer.current = setTimeout(() => setPressed(null), 140); onKey(k) }
  // Back closes it, before anything else hears the key.
  useEffect(() => {
    const onBack = (e: KeyboardEvent) => { if (isBack(e)) { e.stopImmediatePropagation(); e.preventDefault(); onClose() } }
    window.addEventListener('keydown', onBack, true)
    return () => window.removeEventListener('keydown', onBack, true)
  }, [onClose])
  // Open over a full player, the sheet says how tall it is (--remote-space on the player), so in portrait the picture
  // moves up to the middle of the room left above it rather than sit half under it.
  const own = useRef<HTMLDivElement | null>(null)
  // Opened by its button, it takes the focus on OK, so a television's remote is in it at once. One that was up already
  // leaves focus where it is.
  useEffect(() => {
    if (document.activeElement?.matches('[aria-pressed]')) own.current?.querySelector<HTMLButtonElement>('.d.enter:not([disabled], [aria-disabled="true"]), button:not([disabled], [aria-disabled="true"])')?.focus({ preventScroll: true })
  }, [])
  useLayoutEffect(() => {
    const el = own.current
    const player = el?.closest<HTMLElement>('.dp, .ap')
    if (!el || !player || docked) return
    const set = () => player.style.setProperty('--remote-space', `${Math.round(el.getBoundingClientRect().height)}px`)
    set()
    player.classList.add('remote-up')
    const ro = new ResizeObserver(set)
    ro.observe(el)
    return () => { ro.disconnect(); player.classList.remove('remote-up'); player.style.removeProperty('--remote-space') }
  }, [docked])
  const name = form === 'video' ? remoteLabel(form) : form.startsWith('dvd') ? 'DVD' : 'Blu-ray'
  const sheet = (
    <KeyCtx.Provider value={{ enabled, press, pressed, why, say: setSaid }}>
      <div ref={own} className={'dp-remote remote-sheet' + (docked ? ' docked' : '')} role="dialog" aria-label={t('{name} remote', { name })}
        onClick={(e) => e.stopPropagation()} onDoubleClick={(e) => e.stopPropagation()}>
        <div className="sheet-head">
          <Key k="eject" cls="round red" title={ejectTip(form)}><IconEject size={16} /></Key>
          <span className="remote-brand">{name}</span>
          <div className="sheet-pages" role="group" aria-label={t('Remote page')}>
            <button type="button" className={'sheet-page' + (page === 'keys' ? ' on' : '')} aria-pressed={page === 'keys'} onClick={() => setPage('keys')}>{t('Keys')}</button>
            <button type="button" className={'sheet-page' + (page === 'numbers' ? ' on' : '')} aria-pressed={page === 'numbers'} aria-label={t('Number keys')} onClick={() => setPage('numbers')}>1 2 3</button>
          </div>
          <button type="button" className="rk round ghost" aria-label={t('Close the remote')} title={t('Close the remote')} onClick={onClose}><IconClose size={14} /></button>
        </div>
        {(note || why) && <div className="remote-note" role="note" aria-live="polite">{said || (note ? tx(note) : '')}</div>}
        {page === 'keys' ? (
          <div className="sheet-keys">
            <div className="sheet-menus">
              <Key k="topmenu" cls="pill" title={t('Top menu (disc title menu)')}>{tx(keyLabel('topmenu', tk('TOP MENU')))}</Key>
              <Key k="menu" cls="pill" title={t("Menu (the root menu, or a Blu-ray's pop-up menu)")}>{tx(keyLabel('menu', tk('MENU')))}</Key>
              <Key k="return" cls="pill" title={t('Return (go back)')}>{tx(keyLabel('return', tk('RETURN')))}</Key>
            </div>
            <div className="remote-dpad">
              <Key k="up" cls="d up" title={t('Up')}><IconUp /></Key>
              <Key k="left" cls="d left" title={t('Left')}><IconLeft /></Key>
              <Key k="enter" cls="d enter" title={t('Enter')}>OK</Key>
              <Key k="right" cls="d right" title={t('Right')}><IconRight /></Key>
              <Key k="down" cls="d down" title={t('Down')}><IconDown /></Key>
            </div>
            <div className="sheet-tracks">
              <Key k="audio" cls="pill" title={t('Audio & language')}>{tx(keyLabel('audio', tk('AUDIO')))}</Key>
              <Key k="subtitle" cls="pill" title={t('Subtitles')}>{tx(keyLabel('subtitle', tk('SUBTITLE')))}</Key>
              <Key k="angle" cls="pill" title={t('Video version (camera angle)')}>{tx(keyLabel('angle', tk('ANGLE')))}</Key>
            </div>
            <div className="sheet-transport">
              <Key k="prev" title={t('Previous chapter')}><IconPrev size={16} /></Key>
              <Key k="rew" title={t('Rewind 10 s')}><IconRew size={16} /></Key>
              <Key k="play" cls="accent" title={t('Play')}><IconPlay size={16} /></Key>
              <Key k="pause" title={t('Pause')}><IconPause size={16} /></Key>
              <Key k="ff" title={t('Forward 30 s')}><IconFf size={16} /></Key>
              <Key k="next" title={t('Next chapter')}><IconNext size={16} /></Key>
              <Key k="stop" title={t('Stop')}><IconStop size={14} /></Key>
            </div>
          </div>
        ) : (
          <div className="sheet-numbers">
            <div className="sheet-digits">
              {[1, 2, 3, 4, 5, 6, 7, 8, 9, 0].map((d) => <Key key={d} k={`digit${d}` as RemoteKey} title={t('Button / chapter {n}', { n: d })}>{d}</Key>)}
            </div>
            <Colours />
          </div>
        )}
      </div>
    </KeyCtx.Provider>
  )
  // Docked, it sits over the page: the mini player is too small to hold it.
  return docked ? createPortal(sheet, document.body) : sheet
}

/** The remote as a floating panel inside the player, on a computer: dragged by its header (or moved with the arrow keys
 * while the header has the focus), kept where it was put, as see-through as the viewer chose. Not modal: the player's
 * own keys go on working, and Escape closes it. */
export function RemoteFloat({ onKey, enabled, onClose, form = 'dvd', note, why }: Omit<Props, 'label'> & { form?: RemoteForm }) {
  const [pressed, setPressed] = useState<RemoteKey | null>(null)
  // The reason of the greyed key that has the focus or was pressed last: it takes the note line's place.
  const [said, setSaid] = useState('')
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined)
  useEffect(() => () => clearTimeout(timer.current), [])
  const press = (k: RemoteKey) => { tapFelt(); setPressed(k); clearTimeout(timer.current); timer.current = setTimeout(() => setPressed(null), 140); onKey(k) }
  const float = useFloatPlace('wms.remote.geom')
  const name = remoteLabel(form)
  return (
    <KeyCtx.Provider value={{ enabled, press, pressed, why, say: setSaid }}>
      <div ref={float.el} className="dp-remote remote-float" style={float.style} role="dialog" aria-label={t('{name} remote', { name })}
        onClick={(e) => e.stopPropagation()} onDoubleClick={(e) => e.stopPropagation()} onPointerDown={(e) => e.stopPropagation()}
        onKeyDown={(e) => { if (isBack(e.nativeEvent) || e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); onClose() } }}>
        {/* The header is the handle: a press on it drags, and with the focus on it the arrows move the remote. */}
        <div className="remote-head" tabIndex={0} role="group" aria-label={t('{name} remote', { name })} onPointerDown={float.startDrag} onKeyDown={float.moveKey}>
          <Key k="eject" cls="round red" title={ejectTip(form)}><IconEject size={16} /></Key>
          <span className="remote-brand">{name}</span>
          <button type="button" className="rk round ghost" title={t('See-through')} aria-label={t('Change how see-through the remote is')} onClick={(e) => { e.stopPropagation(); float.cycleAlpha() }}><IconContrast size={14} /></button>
          <button type="button" className="rk round ghost" title={t('Close the remote')} aria-label={t('Close the remote')} onClick={(e) => { e.stopPropagation(); onClose() }}><IconClose size={14} /></button>
        </div>
        {(note || why) && <div className="remote-note" role="note" aria-live="polite">{said || (note ? tx(note) : '')}</div>}
        <div className="remote-row r2">
          <Key k="topmenu" cls="pill" title={t('Top menu (disc title menu)')}>{tx(keyLabel('topmenu', tk('TOP MENU')))}</Key>
          <Key k="menu" cls="pill" title={t("Menu (the root menu, or a Blu-ray's pop-up menu)")}>{tx(keyLabel('menu', tk('MENU')))}</Key>
        </div>
        <div className="remote-dpad">
          <Key k="up" cls="d up" title={t('Up')}><IconUp /></Key>
          <Key k="left" cls="d left" title={t('Left')}><IconLeft /></Key>
          <Key k="enter" cls="d enter" title={t('Enter')}>OK</Key>
          <Key k="right" cls="d right" title={t('Right')}><IconRight /></Key>
          <Key k="down" cls="d down" title={t('Down')}><IconDown /></Key>
        </div>
        <div className="remote-row r2">
          <Key k="return" cls="pill" title={t('Return (go back)')}>{tx(keyLabel('return', tk('RETURN')))}</Key>
          <Key k="angle" cls="pill" title={t('Video version (camera angle)')}>{tx(keyLabel('angle', tk('ANGLE')))}</Key>
        </div>
        <div className="remote-row r2">
          <Key k="audio" cls="pill" title={t('Audio & language')}>{tx(keyLabel('audio', tk('AUDIO')))}</Key>
          <Key k="subtitle" cls="pill" title={t('Subtitles')}>{tx(keyLabel('subtitle', tk('SUBTITLE')))}</Key>
        </div>
        <div className="remote-row r4">
          <Key k="prev" title={t('Previous chapter')}><IconPrev size={16} /></Key>
          <Key k="rew" title={t('Rewind 10 s')}><IconRew size={16} /></Key>
          <Key k="ff" title={t('Forward 30 s')}><IconFf size={16} /></Key>
          <Key k="next" title={t('Next chapter')}><IconNext size={16} /></Key>
        </div>
        <div className="remote-row r3">
          <Key k="stop" title={t('Stop')}><IconStop size={14} /></Key>
          <Key k="play" cls="accent" title={t('Play')}><IconPlay size={16} /></Key>
          <Key k="pause" title={t('Pause')}><IconPause size={16} /></Key>
        </div>
        <Colours />
        <div className="remote-row r3 remote-digits">
          {[1, 2, 3, 4, 5, 6, 7, 8, 9].map((d) => <Key key={d} k={`digit${d}` as RemoteKey} title={t('Button / chapter {n}', { n: d })}>{d}</Key>)}
          <span />
          <Key k="digit0" title={t('Button / chapter {n}', { n: 0 })}>0</Key>
          <span />
        </div>
      </div>
    </KeyCtx.Provider>
  )
}

/** The same remote laid out as one strip above (or below) the timeline, for viewers who prefer it out of the picture. */
export function RemoteBar({ onKey, enabled, note, why, below = false, form }: { onKey: (k: RemoteKey) => void; enabled: (k: RemoteKey) => boolean; note?: string; why?: (k: RemoteKey) => string; below?: boolean; form?: RemoteForm }) {
  const head = form ? kindLabel(form) : ''
  return (
    <KeyCtx.Provider value={{ enabled, press: (k) => { tapFelt(); onKey(k) }, pressed: null, why, say: () => {} }}>
      <div className={'dp-remote-bar' + (below ? ' below' : '')} role="toolbar" aria-label={t('Disc remote')} onClick={(e) => e.stopPropagation()}>
        {head && <span className="rb-title">{t('{name} remote', { name: tx(head) })}</span>}
        {note && <span className="rb-note" role="note">{tx(note)}</span>}
        <BarKey k="topmenu" label={t('Top menu')}>{tx(keyLabel('topmenu', tk('TOP MENU')))}</BarKey>
        <BarKey k="menu" label={t('Menu')}>{tx(keyLabel('menu', tk('MENU')))}</BarKey>
        <BarKey k="return" label={t('Return')}>{tx(keyLabel('return', tk('RETURN')))}</BarKey>
        <span className="rb-sep" />
        <span className="rb-arrows">
          <BarKey k="left" label={t('Left')}><IconLeft size={16} /></BarKey>
          <BarKey k="up" label={t('Up')}><IconUp size={16} /></BarKey>
          <BarKey k="enter" label={t('Enter')} cls="accent">OK</BarKey>
          <BarKey k="down" label={t('Down')}><IconDown size={16} /></BarKey>
          <BarKey k="right" label={t('Right')}><IconRight size={16} /></BarKey>
        </span>
        <span className="rb-sep" />
        <BarKey k="audio" label={t('Audio & language')}>{tx(keyLabel('audio', tk('AUDIO')))}</BarKey>
        <BarKey k="subtitle" label={t('Subtitles')}>{tx(keyLabel('subtitle', tk('SUBTITLE')))}</BarKey>
        <BarKey k="angle" label={t('Video version (camera angle)')}>{tx(keyLabel('angle', tk('ANGLE')))}</BarKey>
        <span className="rb-sep hide-narrow" />
        <span className="rb-digits hide-narrow">
          {[1, 2, 3, 4, 5, 6, 7, 8, 9, 0].map((d) => <BarKey key={d} k={`digit${d}` as RemoteKey} label={t('Button or chapter {n}', { n: d })}>{d}</BarKey>)}
        </span>
        <span className="rb-sep hide-narrow" />
        <span className="rb-colours hide-narrow">
          {COLOUR_KEYS.map((c, i) => <BarKey key={c} k={c} label={t('{colour} (F{n})', { colour: tx(COLOUR_NAMES[c]), n: i + 1 })} cls={'colour key-' + c}><span aria-hidden="true" /></BarKey>)}
        </span>
        <BarKey k="eject" label={t('Eject the disc')} cls="red"><IconEject size={14} /></BarKey>
      </div>
    </KeyCtx.Provider>
  )
}

function BarKey({ k, children, label, cls = '' }: { k: RemoteKey; children: React.ReactNode; label: string; cls?: string }) {
  const { enabled, press } = useContext(KeyCtx)
  return <button type="button" className={'rb ' + cls} disabled={!enabled(k)} title={label} aria-label={label} onClick={(e) => { e.stopPropagation(); press(k) }}>{children}</button>
}
