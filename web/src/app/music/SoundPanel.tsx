// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The sound settings beside Now playing: how one song follows another, and the equaliser. Kept on this device.
import { t } from '../../i18n'
import { IconClose } from '../../icons'
import { Button, IconButton } from '../../ui/Button'
import { Select, Switch } from '../../ui/Field'
import { CROSSFADES, EQ_FREQS, EQ_PRESETS, isAppleMobile, SOUND_DEFAULTS } from './sound'
import type { Engine } from './useEngine'

const hz = (f: number) => (f >= 1000 ? t('{n} kHz', { n: f / 1000 }) : t('{n} Hz', { n: f }))

export function SoundPanel({ engine, close }: { engine: Engine; close: () => void }) {
  const s = engine.sound
  const apple = isAppleMobile()
  const band = (label: string, value: number, set: (v: number) => void, key: string | number) => (
    <label className="mu-band" key={key}>
      <span>{label}</span>
      <input type="range" min={-12} max={12} step={1} value={value} disabled={!s.eqOn} aria-valuetext={t('{n} dB', { n: value })} onChange={(e) => set(Number(e.target.value))} />
      <span className="mu-num">{t('{n} dB', { n: value })}</span>
    </label>
  )
  return (
    <section className="mu-panel" aria-label={t('Sound settings')}>
      <header className="mu-panel-head">
        <h2>{t('Sound settings')}</h2>
        <IconButton label={t('Hide the sound settings')} hideTip onClick={close}><IconClose /></IconButton>
      </header>
      {apple && <p className="mu-none">{t('iPhones and iPads don’t let an app blend songs or change the tone.')}</p>}
      <div className="mu-set"><span>{t('No gap between songs')}</span><Switch label={t('No gap between songs')} checked={s.gapless} onChange={(gapless) => engine.setSound({ gapless })} /></div>
      {!apple && <label className="mu-set"><span>{t('Even out loudness')}</span>
        <Select value={s.replayGain} onChange={(e) => engine.setSound({ replayGain: e.target.value as typeof s.replayGain })}
          options={[{ value: 'off', label: t('Off') }, { value: 'track', label: t('Each song') }, { value: 'album', label: t('By album') }]} />
      </label>}
      {!apple && <label className="mu-set"><span>{t('Crossfade')}</span>
        <Select value={String(s.crossfade)} onChange={(e) => engine.setSound({ crossfade: Number(e.target.value) })}
          options={CROSSFADES.map((n) => ({ value: String(n), label: n ? t('{n} seconds', { n }) : t('Off') }))} />
      </label>}
      {!apple && s.crossfade > 0 && <div className="mu-set"><span>{t('Crossfade within an album too')}</span><Switch label={t('Crossfade within an album too')} checked={s.crossfadeAlbums} onChange={(crossfadeAlbums) => engine.setSound({ crossfadeAlbums })} /></div>}
      {!apple && <>
        <div className="mu-set"><span>{t('Equaliser')}</span><Switch label={t('Equaliser')} checked={s.eqOn} onChange={(eqOn) => engine.setSound({ eqOn })} /></div>
        <label className="mu-set"><span>{t('Preset')}</span>
          <Select value={s.eqPreset} disabled={!s.eqOn} onChange={(e) => { const p = EQ_PRESETS.find((x) => x.id === e.target.value); if (p) engine.setSound({ eqPreset: p.id, eqGains: p.gains }) }}>
            {EQ_PRESETS.map((p) => <option key={p.id} value={p.id}>{t(p.name)}</option>)}
            {s.eqPreset === 'own' && <option value="own">{t('My own')}</option>}
          </Select>
        </label>
        {band(t('Preamp'), s.preamp, (preamp) => engine.setSound({ preamp }), 'preamp')}
        {EQ_FREQS.map((f, i) => band(hz(f), s.eqGains[i], (v) => engine.setSound({ eqPreset: 'own', eqGains: s.eqGains.map((g, n) => (n === i ? v : g)) }), f))}
      </>}
      <Button size="sm" onClick={() => engine.setSound(SOUND_DEFAULTS)}>{t('Reset')}</Button>
    </section>
  )
}
