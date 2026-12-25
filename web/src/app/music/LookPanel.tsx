// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// How Now playing looks, for every song or for this one. Every choice is a small still picture to press, drawn from
// the lists in look.ts: a look added there gets its tile here by itself (and its own drawing once lookpanel.css has one).
import { useRef, useState, type KeyboardEvent } from 'react'
import { t } from '../../i18n'
import { IconCheck, IconClose } from '../../icons'
import { Button, IconButton } from '../../ui/Button'
import { Switch } from '../../ui/Field'
import { Cover } from './cover'
import { ART_STYLES, BACKDROPS, CANVAS_PLACES, DEFAULT_LOOK, LAYOUTS, setSongLook, VIZ_ART, VIZ_TEXT, type Look, type MusicPrefs } from './look'
import './lookpanel.css'

type Group = 'art' | 'layout' | 'back' | 'place' | 'vizart' | 'viztext'
type Opt = { id: string; name: string }
type Scope = 'all' | 'album' | 'song'

// A list of look.ts, whichever way it is written: [id, name] pairs, or records with an id and a name.
function opts(list: readonly unknown[]): Opt[] {
  return list.flatMap((x): Opt[] => {
    if (Array.isArray(x)) return typeof x[0] === 'string' ? [{ id: x[0], name: String(x[1] ?? x[0]) }] : []
    if (!x || typeof x !== 'object') return []
    const r = x as Record<string, unknown>
    const id = r.id ?? r.value
    return typeof id === 'string' ? [{ id, name: String(r.name ?? r.label ?? id) }] : []
  })
}

// The still picture of one choice. Its class and data-look carry the id, and lookpanel.css draws from those.
function Picture({ group, id, cover, small }: { group: Group; id: string; cover: string | undefined; small: string | undefined }) {
  if (group === 'art') return (
    <span className="lk-pic lk-art" data-look={id} aria-hidden="true">
      <span className="lk-disc" /><Cover className="lk-cover" src={cover} /><span className="lk-extra" />
    </span>
  )
  return (
    <span className={'lk-pic lk-screen lk-' + group} data-look={id} aria-hidden="true">
      {group === 'back' && (id === 'blur' || id === 'cover') && <Cover className="lk-fill" src={id === 'blur' ? small : cover} />}
      <span className="lk-behind" />
      {group === 'viztext' ? <span className="lk-lines" /> : <Cover className="lk-mini" src={cover} />}
      <span className="lk-extra" />
    </span>
  )
}

// One choice out of a list, as pictures: a radio group with one Tab stop. The arrows move and choose, by row and by
// column; at an edge an arrow isn't used, so a remote carries on to whatever is beside the group.
function Tiles({ label, titled, group, value, options, pick, cover, small }: {
  label: string; titled?: boolean; group: Group; value: string; options: Opt[]; pick: (id: string) => void; cover: string | undefined; small: string | undefined
}) {
  const box = useRef<HTMLDivElement | null>(null)
  const at = Math.max(0, options.findIndex((o) => o.id === value))
  const onKey = (e: KeyboardEvent) => {
    const tiles = Array.from(box.current?.querySelectorAll<HTMLElement>('[role=radio]') ?? [])
    const here = tiles.indexOf(document.activeElement as HTMLElement)
    if (here < 0 || !box.current) return
    const rtl = getComputedStyle(box.current).direction === 'rtl'
    const across = tiles.filter((x) => x.offsetTop === tiles[0].offsetTop).length || 1
    let to = -1
    if (e.key === (rtl ? 'ArrowRight' : 'ArrowLeft')) to = here % across === 0 ? -1 : here - 1
    else if (e.key === (rtl ? 'ArrowLeft' : 'ArrowRight')) to = here % across === across - 1 ? -1 : here + 1
    else if (e.key === 'ArrowUp') to = here - across
    else if (e.key === 'ArrowDown') to = here + across
    else if (e.key === 'Home') to = 0
    else if (e.key === 'End') to = tiles.length - 1
    if (to < 0 || to >= tiles.length || to === here) return
    e.preventDefault()
    pick(options[to].id)
    tiles[to].focus()
  }
  return (
    <div className="lk-group">
      {/* A group of one choice has its name from the heading over it. */}
      {!titled && <h4 className="lk-label">{label}</h4>}
      <div ref={box} className="lk-tiles" role="radiogroup" aria-label={label} onKeyDown={onKey}>
        {options.map((o, i) => (
          <button key={o.id} type="button" role="radio" aria-checked={o.id === value} tabIndex={i === at ? 0 : -1} className="lk-tile" onClick={() => pick(o.id)}>
            <Picture group={group} id={o.id} cover={cover} small={small} />
            <span className="lk-name">{t(o.name)}</span>
            {o.id === value && <span className="lk-on" aria-hidden="true"><IconCheck /></span>}
          </button>
        ))}
      </div>
    </div>
  )
}

export function LookPanel({ prefs, change, songId, albumId, visualizer, close, cover, smallCover }: {
  prefs: MusicPrefs; change: (to: Partial<MusicPrefs>) => void; songId: string | null; albumId: string | null; visualizer: boolean; close: () => void
  /** The song's cover, as the player already shows it, and its tiny copy (the one behind "Blurred cover"). */
  cover?: string; smallCover?: string
}) {
  // Whose look is being changed: every song's, this album's or this song's. It opens on the closest one there is.
  const [picked, setPicked] = useState<Scope>(() => (songId && prefs.songLooks[songId] ? 'song' : albumId && prefs.albumLooks[albumId] ? 'album' : 'all'))
  const scope: Scope = (picked === 'song' && !songId) || (picked === 'album' && !albumId) ? 'all' : picked
  const album = albumId ? prefs.albumLooks[albumId] : undefined
  const song = songId ? prefs.songLooks[songId] : undefined
  const look: Look = { ...prefs.look, ...(scope !== 'all' ? album : undefined), ...(scope === 'song' ? song : undefined) }
  const set = (to: Partial<Look>) => {
    if (scope === 'song') change({ songLooks: setSongLook(prefs.songLooks, songId!, to) })
    else if (scope === 'album') change({ albumLooks: setSongLook(prefs.albumLooks, albumId!, to) })
    else change({ look: { ...prefs.look, ...to } })
  }
  // A closer look than the one being changed hides the changes, and is said so with the way to drop it.
  const hiding = scope !== 'song' && song ? 'song' : scope === 'all' && album ? 'album' : null
  const drop = (which: 'song' | 'album') => change(which === 'song' ? { songLooks: setSongLook(prefs.songLooks, songId!, null) } : { albumLooks: setSongLook(prefs.albumLooks, albumId!, null) })
  const tiles = (label: string, group: Group, value: string, list: readonly unknown[], pick: (id: string) => void, titled?: boolean) => (
    <Tiles titled={titled} label={label} group={group} value={value} options={opts(list)} pick={pick} cover={cover || undefined} small={smallCover || cover || undefined} />
  )
  // Back to how it comes: the look in hand (every song's, or this song's own) and, for every song, the choices beside it.
  const reset = () => (scope !== 'all' ? set({ ...DEFAULT_LOOK }) : change({ look: { ...DEFAULT_LOOK }, vizArt: 'off', vizText: 'middle', fade: false }))
  // Another cover shape and another backdrop out of the ones on offer, never the pair already showing.
  const other = (ids: string[], now: string) => { const rest = ids.filter((id) => id !== now); return rest.length ? rest[Math.floor(Math.random() * rest.length)] : now }
  const surprise = () => set({
    art: other(opts(ART_STYLES).map((o) => o.id), look.art) as Look['art'],
    layout: other(opts(LAYOUTS).map((o) => o.id), look.layout) as Look['layout'],
    backdrop: other(opts(BACKDROPS).map((o) => o.id).filter((id) => id !== 'visualizer' || visualizer), look.backdrop) as Look['backdrop'],
  })
  return (
    <section className="mu-panel lk" aria-label={t('Look')}>
      <header className="mu-panel-head">
        <h2>{t('Look')}</h2>
        <IconButton label={t('Hide the look settings')} hideTip onClick={close}><IconClose /></IconButton>
      </header>
      {songId && <div className="mu-row" role="group" aria-label={t('Which songs')}>
        <Button size="sm" aria-pressed={scope === 'all'} onClick={() => setPicked('all')}>{t('Every song')}</Button>
        {albumId && <Button size="sm" aria-pressed={scope === 'album'} onClick={() => setPicked('album')}>{t('This album')}</Button>}
        <Button size="sm" aria-pressed={scope === 'song'} onClick={() => setPicked('song')}>{t('This song')}</Button>
      </div>}
      {hiding && <div className="mu-row lk-hiding">
        <span role="status">{hiding === 'song' ? t('This song has a look of its own.') : t('This album has a look of its own.')}</span>
        <Button size="sm" onClick={() => drop(hiding)}>{t('Remove it')}</Button>
      </div>}
      <div className="mu-row lk-quick">
        <Button size="sm" onClick={surprise}>{t('Surprise me')}</Button>
        <Button size="sm" onClick={reset}>{t('Reset to default')}</Button>
      </div>
      <div className="lk-section">
        <h3>{t('Cover')}</h3>
        {tiles(t('Cover'), 'art', look.art, ART_STYLES, (art) => set({ art: art as Look['art'] }), true)}
        <div className="mu-set"><span>{t('Reflection')}</span><Switch label={t('Reflection')} checked={look.reflection} onChange={(reflection) => set({ reflection })} /></div>
        <div className="mu-set"><span>{t('Pulse with the music')}</span><Switch label={t('Pulse with the music')} checked={look.pulse} onChange={(pulse) => set({ pulse })} /></div>
      </div>
      <div className="lk-section">
        <h3>{t('Layout')}</h3>
        {tiles(t('Layout'), 'layout', look.layout, LAYOUTS, (layout) => set({ layout: layout as Look['layout'] }), true)}
      </div>
      <div className="lk-section">
        <h3>{t('Background')}</h3>
        {tiles(t('Background'), 'back', look.backdrop, BACKDROPS.filter((x) => opts([x])[0]?.id !== 'visualizer' || visualizer), (backdrop) => set({ backdrop: backdrop as Look['backdrop'] }), true)}
        {look.backdrop === 'canvas' && tiles(t('Canvas place'), 'place', look.canvasPlace, CANVAS_PLACES, (canvasPlace) => set({ canvasPlace: canvasPlace as Look['canvasPlace'] }))}
        {visualizer && look.backdrop === 'visualizer' && <>
          {tiles(t('Cover over the visualizer'), 'vizart', prefs.vizArt, VIZ_ART, (vizArt) => change({ vizArt: vizArt as MusicPrefs['vizArt'] }))}
          {tiles(t('Words and controls'), 'viztext', prefs.vizText, VIZ_TEXT, (vizText) => change({ vizText: vizText as MusicPrefs['vizText'] }))}
        </>}
        <div className="mu-set"><span>{t('Fade the controls away')}</span><Switch label={t('Fade the controls away')} checked={prefs.fade} onChange={(fade) => change({ fade })} /></div>
      </div>
      {((scope === 'song' && !!song) || (scope === 'album' && !!album)) && <Button size="sm" onClick={() => { drop(scope as 'song' | 'album'); setPicked('all') }}>{t('Use the look of every song')}</Button>}
    </section>
  )
}
