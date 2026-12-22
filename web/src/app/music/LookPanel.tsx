// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// How Now playing looks, for every song or for this one.
import { useState } from 'react'
import { t } from '../../i18n'
import { IconClose } from '../../icons'
import { Button, IconButton } from '../../ui/Button'
import { Select, Switch } from '../../ui/Field'
import { ART_STYLES, BACKDROPS, CANVAS_PLACES, setSongLook, VIZ_ART, VIZ_TEXT, type Look, type MusicPrefs } from './look'

export function LookPanel({ prefs, change, songId, visualizer, close }: {
  prefs: MusicPrefs; change: (to: Partial<MusicPrefs>) => void; songId: string | null; visualizer: boolean; close: () => void
}) {
  const [one, setOne] = useState(!!(songId && prefs.songLooks[songId]))
  const own = one && songId ? prefs.songLooks[songId] : undefined
  const look: Look = { ...prefs.look, ...own }
  const set = (to: Partial<Look>) => (one && songId ? change({ songLooks: setSongLook(prefs.songLooks, songId, to) }) : change({ look: { ...prefs.look, ...to } }))
  const choose = <T extends string>(label: string, value: T, options: [T, string][], pick: (v: T) => void) => (
    <label className="mu-set"><span>{label}</span>
      <Select value={value} onChange={(e) => pick(e.target.value as T)} options={options.map(([v, name]) => ({ value: v, label: t(name) }))} /></label>
  )
  return (
    <section className="mu-panel" aria-label={t('Look')}>
      <header className="mu-panel-head">
        <h2>{t('Look')}</h2>
        <IconButton label={t('Hide the look settings')} hideTip onClick={close}><IconClose /></IconButton>
      </header>
      {songId && <div className="mu-row" role="group" aria-label={t('Which songs')}>
        <Button size="sm" aria-pressed={!one} onClick={() => setOne(false)}>{t('Every song')}</Button>
        <Button size="sm" aria-pressed={one} onClick={() => setOne(true)}>{t('This song')}</Button>
      </div>}
      {choose(t('Cover shape'), look.art, ART_STYLES, (art) => set({ art }))}
      {choose(t('Behind'), look.backdrop, BACKDROPS.filter(([id]) => id !== 'visualizer' || visualizer), (backdrop) => set({ backdrop }))}
      {look.backdrop === 'canvas' && choose(t('Canvas place'), look.canvasPlace, CANVAS_PLACES, (canvasPlace) => set({ canvasPlace }))}
      <div className="mu-set"><span>{t('Reflection')}</span><Switch label={t('Reflection')} checked={look.reflection} onChange={(reflection) => set({ reflection })} /></div>
      <div className="mu-set"><span>{t('Pulse with the music')}</span><Switch label={t('Pulse with the music')} checked={look.pulse} onChange={(pulse) => set({ pulse })} /></div>
      {one && songId && !!prefs.songLooks[songId] && <Button size="sm" onClick={() => { change({ songLooks: setSongLook(prefs.songLooks, songId, null) }); setOne(false) }}>{t('Use the look of every song')}</Button>}
      {visualizer && look.backdrop === 'visualizer' && <>
        {choose(t('Cover over the visualizer'), prefs.vizArt, VIZ_ART, (vizArt) => change({ vizArt }))}
        {choose(t('Words and controls'), prefs.vizText, VIZ_TEXT, (vizText) => change({ vizText }))}
      </>}
      <div className="mu-set"><span>{t('Fade the controls away')}</span><Switch label={t('Fade the controls away')} checked={prefs.fade} onChange={(fade) => change({ fade })} /></div>
    </section>
  )
}
