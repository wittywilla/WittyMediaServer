// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A logo without a background of its own is shown white on dark and dark on light: both stand here side by side, each
// can be replaced with one's own, and how the server draws them can be chosen.

import { useState, type FormEvent } from 'react'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input, Select } from '../../ui/Field'
import { getLogoImagePath, removeOwnLogoVariant, setLogoDrawing, uploadOwnLogoVariant, type Logo, type LogoDraw } from '../api/client.generated'
import { BASE, type Http } from '../api/http'

type Props = {
  http: Http; logo: Logo; busy: boolean; types: readonly ('image/png' | 'image/jpeg' | 'image/gif' | 'image/webp' | 'image/svg+xml')[]
  run: (what: () => Promise<void>) => Promise<void>; took: (l: Logo) => void; refuse: (why: string) => void
}

export function LogoDrawn({ http, logo, busy, types, run, took, refuse }: Props) {
  const [cut, setCut] = useState(String(logo.cut ?? 0))
  const draw = (to: LogoDraw, at = Number(cut)) => run(async () => took(await setLogoDrawing(http, logo.id, { draw: to, cut: Math.min(255, Math.max(0, Math.round(at) || 0)) })))
  const apply = (e: FormEvent) => { e.preventDefault(); void draw(logo.draw ?? 'auto') }
  return (
    <>
      <ul className="te-drawn">
        {(['white', 'dark'] as const).map((v) => {
          const own = logo.own?.includes(v)
          const label = v === 'white' ? t('On dark backgrounds') : t('On light backgrounds')
          return (
            <li key={v}>
              <div className={'te-plate ' + v}><img src={BASE + getLogoImagePath(logo.id, { variant: v }) + '&v=' + logo.version} alt={label} /></div>
              <span>{label}</span>
              <div className="te-row">
                <label className="btn sm">
                  {t('Use your own')}
                  <input className="sr-only" type="file" accept={types.join(',')} disabled={busy} aria-label={v === 'white' ? t('Upload your own for dark backgrounds') : t('Upload your own for light backgrounds')}
                    onChange={(e) => {
                      const f = e.target.files?.[0]; e.target.value = ''
                      if (!f) return
                      const type = types.find((x) => x === f.type)
                      if (!type || f.size > 8 * 1024 * 1024) { refuse(t('Choose a picture of at most 8 MB.')); return }
                      void run(async () => took(await uploadOwnLogoVariant(http, logo.id, v, f, type)))
                    }} />
                </label>
                {own && <Button size="sm" variant="ghost" disabled={busy} onClick={() => void run(async () => took(await removeOwnLogoVariant(http, logo.id, v)))}>{t('Remove your own')}</Button>}
              </div>
            </li>
          )
        })}
      </ul>
      <details>
        <summary>{t('Advanced')}</summary>
        <form className="te-stack" onSubmit={apply}>
          <Field label={t('How these two are drawn')} hint={t('For a picture the server gets wrong.')}>
            <Select value={logo.draw ?? 'auto'} disabled={busy} onChange={(e) => void draw(e.target.value as LogoDraw)} options={[
              { value: 'auto', label: t('Let the server decide') }, { value: 'shape', label: t('One-color shape') },
              { value: 'invert', label: t('Swap light and dark') }, { value: 'colour', label: t('Keep its colors') },
            ]} />
          </Field>
          <Field label={t('How different a color must be to count on its own')} hint={t('0 to 255. 0 lets the server decide.')}>
            <Input type="number" inputMode="numeric" min={0} max={255} value={cut} disabled={busy} onChange={(e) => setCut(e.target.value)} />
          </Field>
          <div className="te-row"><Button type="submit" size="sm" busy={busy}>{t('Apply')}</Button></div>
        </form>
      </details>
    </>
  )
}
