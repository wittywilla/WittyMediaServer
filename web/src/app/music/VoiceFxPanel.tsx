// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Karaoke's voice settings: nine voices to start from, and every control for a computer with a mouse or trackpad.
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Select } from '../../ui/Field'
import { useMedia } from '../../ui/useMedia'
import { TvPart } from '../tv/OnAComputer'
import { FX_GROUPS, FX_OFF, FX_PRESETS, fxValue, presetFx, whichPreset, type Fx } from './voiceFx'

export function VoiceFxPanel({ fx, set }: { fx: Fx; set: (fx: Fx) => void }) {
  const fine = useMedia('(pointer: fine) and (min-width: 700px)')
  const preset = whichPreset(fx)
  return (
    <div className="mu-fx">
      <label className="mu-set"><span>{t('Voice preset')}</span>
        <Select value={preset} onChange={(e) => { if (e.target.value) set(presetFx(e.target.value)) }}>
          {!preset && <option value="">{t('My own')}</option>}
          {FX_PRESETS.map((p) => <option key={p.id} value={p.id}>{t(p.name)}</option>)}
        </Select>
      </label>
      {!fine ? <p className="mu-none">{t('Voice settings need a bigger screen and a mouse or trackpad.')}</p> : <TvPart id="karaoke.voice-advanced">
        {FX_GROUPS.map((g) => (
          <fieldset key={g.title}>
            <legend>{t(g.title)}</legend>
            {g.controls.map((c) => (
              <label className="mu-fxrow" key={c.id} title={t(c.help)}>
                <span>{t(c.label)}</span>
                <input type="range" min={c.min} max={c.max} step={c.step} value={fx[c.id]} aria-valuetext={fxValue(c, fx[c.id], t)} onChange={(e) => set({ ...fx, [c.id]: Number(e.target.value) })} />
                <span className="mu-num">{fxValue(c, fx[c.id], t)}</span>
              </label>
            ))}
          </fieldset>
        ))}
        <Button size="sm" variant="ghost" onClick={() => set(FX_OFF)}>{t('Reset')}</Button>
      </TvPart>}
    </div>
  )
}
