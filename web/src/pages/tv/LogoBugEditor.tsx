// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useId, useState } from 'react'
import { api } from '../../api'
import { Segmented, Switch } from '../../ui'
import { BugMark } from './BugOverlay'
import { useLook } from './look'
import { bugOver, bugRect, cleanBug, CORNERS, DEFAULT_BUG, FITS, OPACITY, SCREENS, SIZE, type BugFit, type Corner, type LogoBug, type Screen } from './logoBug'
import type { GuideChannel } from './tvApi'
import './bugeditor.css'
import { num, t, tk } from '../../i18n'

// The channel logo over the picture: whether it shows, its corner, how see-through and how big, and
// over which of what plays. The same controls for the server's default (Settings, WittyTV) and for
// one channel (its editor, which can follow that default). A preview beside them shows the corner,
// size and opacity as the player draws them, over a still picture and then over a commercial.

const CORNER_NAMES: Record<Corner, string> = { 'top-left': tk('Top left'), 'top-right': tk('Top right'), 'bottom-left': tk('Bottom left'), 'bottom-right': tk('Bottom right') }
const SCREEN_NAMES: Record<Screen, [string, string]> = {
  programme: [tk('Programmes'), tk('Films and episodes')],
  commercial: [tk('Commercials'), tk('Including those that fill a gap')],
  bumper: [tk('Bumpers and filler'), tk('Idents, promos and anything between')],
  slate: [tk('Slates'), tk('The “back soon” card when nothing plays')],
}

// What the logo's corners are the corners of. The first follows what's playing: a 4:3 programme
// keeps the logo on its picture, off the bars beside it.
const FIT_NAMES: Record<BugFit, [string, string]> = {
  picture: [tk('Fit to the video’s aspect ratio'), tk('The corners of the picture of whatever is playing, by its own shape: a 4:3 programme keeps the logo on its picture, not on the bars beside it.')],
  wide: [tk('Fit to 16:9'), tk('The corners of a 16:9 frame in the middle of the screen, where a broadcaster’s logo sits, whatever the programme’s shape.')],
  screen: [tk('Fit to screen size'), tk('The corners of the whole screen or window, whatever is playing.')],
}

type Mark = Pick<GuideChannel, 'logo' | 'name' | 'brand'>

// The server's default, for a channel that follows it.
export function useDefaultBug(): LogoBug | null {
  const [b, setB] = useState<LogoBug | null>(null)
  useEffect(() => {
    api.get<Record<string, string>>('/tv/settings').then((s) => { try { setB(cleanBug(JSON.parse(s.tvLogoBug || 'null') || DEFAULT_BUG)) } catch { setB(DEFAULT_BUG) } }).catch(() => setB(DEFAULT_BUG))
  }, [])
  return b
}

function Slider({ label, value, min, max, step, unit, onChange }: { label: string; value: number; min: number; max: number; step: number; unit: string; onChange: (v: number) => void }) {
  const id = useId()
  return (
    <div className="tve-bug-slider">
      <label htmlFor={id}>{label}</label>
      <input id={id} type="range" min={min} max={max} step={step} value={value} aria-valuetext={num(value) + unit} onChange={(e) => onChange(Number(e.target.value))} />
      <output htmlFor={id}>{num(value)}{unit}</output>
    </div>
  )
}

// A rectangle inside the 200 by 100 preview screen, as shares of it.
const pct = (r: { left: number; top: number; width: number; height: number }) =>
  ({ left: `${r.left / 2}%`, top: `${r.top}%`, width: `${r.width / 2}%`, height: `${r.height}%` })

// A still "picture" to preview on: drawn, never the owner's media.
function Preview({ bug, ch, onCorner }: { bug: LogoBug; ch: Mark; onCorner?: (c: Corner) => void }) {
  const look = useLook()
  const [what, setWhat] = useState<Screen>('programme')
  const shown = bugOver(bug, what)
  return (
    <figure className="tve-bug-preview">
      <div className="tve-bug-screen">
        <div className={'tve-bug-picture ' + what} />
        <div className="tve-bug-frame" />
        <div className="ctv-bugbox" style={pct(bugRect(bug.fit, 200, 100, 4, 3))}>
          <BugMark bug={bug} ch={ch} look={look} shown={shown} fallback={<span className="ctv-bug-name">{ch.name || t('Channel')}</span>} />
        </div>
        {/* The corners can be picked on the picture itself, too. */}
        {onCorner && CORNERS.map((c) => <button key={c} type="button" tabIndex={-1} aria-hidden="true" aria-label={t(CORNER_NAMES[c])} title={t(CORNER_NAMES[c])} className="tve-bug-hit" data-corner={c} onClick={() => onCorner(c)} />)}
        <span className="tve-bug-what">{what === 'programme' ? t('A programme') : what === 'commercial' ? t('A commercial') : what === 'bumper' ? t('A bumper') : t('A slate')}</span>
      </div>
      <figcaption>
        <Segmented<Screen> label={t('Preview it over')} value={what} onChange={setWhat} options={SCREENS.map((s) => ({ value: s, label: t(SCREEN_NAMES[s][0]) }))} />
        <small className="tvs-help">{shown ? t('The logo shows over this.') : bug.on ? t('The logo stays off over this.') : t('The logo is off.')}</small>
      </figcaption>
    </figure>
  )
}

export function BugControls({ bug, set, ch }: { bug: LogoBug; set: (b: LogoBug) => void; ch: Mark }) {
  const up = (p: Partial<LogoBug>) => set(cleanBug({ ...bug, ...p }))
  const toggle = (s: Screen) => up({ over: bug.over.includes(s) ? bug.over.filter((x) => x !== s) : [...bug.over, s] })
  return (
    <div className="tve-bug">
      <div className="tve-bug-controls">
        <div className="tve-bug-row">
          <span id="tve-bug-on">{t('Show the logo over the picture')}</span>
          <Switch checked={bug.on} labelledBy="tve-bug-on" onChange={(v) => up({ on: v })} />
        </div>
        <fieldset className="tve-bug-set" disabled={!bug.on}>
          <legend>{t('Corner')}</legend>
          <Segmented<Corner> label={t('Corner')} value={bug.corner} onChange={(c) => up({ corner: c })} options={CORNERS.map((c) => ({ value: c, label: t(CORNER_NAMES[c]) }))} />
        </fieldset>
        <fieldset className="tve-bug-set" disabled={!bug.on}>
          <legend>{t('Fit')}</legend>
          <Segmented<BugFit> label={t('Fit')} value={bug.fit} onChange={(f) => up({ fit: f })} options={FITS.map((f) => ({ value: f, label: t(FIT_NAMES[f][0]) }))} />
          <small className="tvs-help">{t(FIT_NAMES[bug.fit][1])}</small>
        </fieldset>
        <fieldset className="tve-bug-set" disabled={!bug.on}>
          <legend className="sr-only">{t('Opacity and size')}</legend>
          <Slider label={t('Opacity')} value={bug.opacity} min={OPACITY.min} max={OPACITY.max} step={OPACITY.step} unit=" %" onChange={(v) => up({ opacity: v })} />
          <Slider label={t("Size, as a share of the picture's height")} value={bug.size} min={SIZE.min} max={SIZE.max} step={SIZE.step} unit=" %" onChange={(v) => up({ size: v })} />
        </fieldset>
        <fieldset className="tve-bug-set" disabled={!bug.on}>
          <legend>{t('Shows over')}</legend>
          <Segmented<'always' | 'chosen'> label={t('Shows over')} value={bug.always ? 'always' : 'chosen'} onChange={(v) => up({ always: v === 'always' })}
            options={[{ value: 'always', label: t('Always, except commercials and bumpers') }, { value: 'chosen', label: t('What I choose') }]} />
          {bug.always ? <small className="tvs-help">{t('The logo stays up over programmes, slates and everything else, and leaves only while a commercial or bumper plays.')}</small> : <>
          <div className="tve-bug-over">
            {SCREENS.map((s) => (
              <label key={s} className="tve-bug-check">
                <input type="checkbox" checked={bug.over.includes(s)} onChange={() => toggle(s)} />
                <span><b>{t(SCREEN_NAMES[s][0])}</b><small>{t(SCREEN_NAMES[s][1])}</small></span>
              </label>
            ))}
          </div>
          {bug.on && !bug.over.length && <small className="tvs-help">{t('Over nothing, it never shows.')}</small>}
          </>}
        </fieldset>
      </div>
      <Preview bug={bug} ch={ch} onCorner={bug.on ? (c) => up({ corner: c }) : undefined} />
    </div>
  )
}

// A channel's own: follows the server's default until the owner chooses for it.
export default function ChannelBugChoice({ bug, set, ch }: { bug?: LogoBug; set: (b: LogoBug | undefined) => void; ch: Mark }) {
  const def = useDefaultBug()
  const own = !!bug
  const shown = bug || def || DEFAULT_BUG
  return (
    <div className="tve-bug-wrap">
      <Segmented<'default' | 'own'> label={t('Logo over the picture')} value={own ? 'own' : 'default'}
        onChange={(v) => set(v === 'own' ? cleanBug(shown) : undefined)}
        options={[{ value: 'default', label: t("Follow the server's default") }, { value: 'own', label: t('Its own') }]} />
      <small className="tvs-help">{own ? t('This channel keeps its own, whatever the default.') : t('Changed for every channel in Settings, Library channels & WittyTV. Choose Its own to set this one apart.')}</small>
      {own ? <BugControls bug={shown} set={set} ch={ch} /> : <div className="tve-bug-follow"><Preview bug={shown} ch={ch} /></div>}
    </div>
  )
}
