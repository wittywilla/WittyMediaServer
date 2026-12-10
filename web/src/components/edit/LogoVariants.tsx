// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useRef, useState } from 'react'
import { api } from '../../api'
import { logoImageUrl, type LogoDraw, type LogoInfo } from '../BrandLogo'
import { t, tk, tx } from '../../i18n'
import { sendPicture } from '../../metadata'
import { Button, Segmented } from '../../ui'
import './edit.css'

// A logo's three versions side by side, for fixing one whose white or dark version came out
// wrong: choose how they're drawn from the original, how fine a difference in colour is cut
// out, or upload white and dark versions of your own. Every screen that shows logos uses
// these (BrandLogo, ChannelLogo), so a fix here is a fix everywhere. What's chosen stays
// through a new download and every redraw (docs/METADATA.md, Logo routes).

export const DEFAULT_CUT = 20 // percent, as the server's layerGap

export const LOGO_DRAWS: { value: LogoDraw; label: string; hint: string }[] = [
  { value: '', label: tk('Automatic'), hint: tk("What's set inside the logo in another colour is cut out, so letters on a disc or a backdrop show through.") },
  { value: 'shape', label: tk('Whole shape'), hint: tk('The whole logo in one colour, with nothing cut out.') },
  { value: 'invert', label: tk('Inverted'), hint: tk("The other way round: what's set inside stays, and what's around it is cut out.") },
  { value: 'colour', label: tk('Full colour'), hint: tk('Not recoloured: the logo in its own colours, on a plate of its own.') },
]

export function drawHint(draw: LogoDraw) {
  const d = LOGO_DRAWS.find((x) => x.value === draw) || LOGO_DRAWS[0]
  return tx(d.hint)
}

type Variant = 'white' | 'dark'

export default function LogoVariants({ logo, onChanged }: { logo: LogoInfo; onChanged: (l: LogoInfo) => void }) {
  const [cur, setCur] = useState<LogoInfo>(logo)
  const [cut, setCut] = useState(logo.cut || DEFAULT_CUT)
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState('')
  const files = { white: useRef<HTMLInputElement | null>(null), dark: useRef<HTMLInputElement | null>(null) }
  // The lookup answer has no `own`: ask for the logo itself.
  useEffect(() => {
    if (!logo.id) return
    api.get<LogoInfo>(`/logos/${logo.id}`).then((l) => { setCur(l); setCut(l.cut || DEFAULT_CUT) }).catch(() => {})
  }, [logo.id, logo.version])
  if (!cur.id || !cur.has) return null
  const draw: LogoDraw = cur.draw || ''
  const own = new Set(cur.own || [])
  const run = async (f: () => Promise<LogoInfo>) => {
    setBusy(true); setErr('')
    try { const l = await f(); setCur(l); onChanged(l) } catch (e: any) { setErr(e.message) } finally { setBusy(false) }
  }
  const setDrawing = (d: LogoDraw, c: number) => run(() => api.put<LogoInfo>(`/logos/${cur.id}/drawing`, { draw: d, cut: c === DEFAULT_CUT ? 0 : c }))
  const upload = (v: Variant, f?: File) => { if (f) void run(() => sendPicture<LogoInfo>(`/logos/${cur.id}/own/${v}`, f, 8)) }
  const remove = (v: Variant) => run(() => api.del<LogoInfo>(`/logos/${cur.id}/own/${v}`))
  const cuts = draw === '' || draw === 'invert'
  const versionName = (v: Variant) => (v === 'white' ? t('White, for dark backgrounds') : t('Dark, for light backgrounds'))
  return (
    <section className="ed-logo-variants" aria-labelledby="ed-logo-variants">
      <h3 id="ed-logo-variants">{t('How it’s drawn')}</h3>
      <p className="muted">{t('Screens show the white or dark version, whichever reads on their background. If one came out wrong, choose another way to draw it, or upload your own.')}</p>
      <div className="ed-logo-variant-row">
        <figure className="ed-logo-variant">
          <span className="ed-logo-variant-box original"><img src={logoImageUrl(cur, 'original')} alt={t('The original logo')} /></span>
          <figcaption>{t('Original')}</figcaption>
        </figure>
        {(['white', 'dark'] as Variant[]).map((v) => (
          <figure key={v} className="ed-logo-variant">
            <span className={'ed-logo-variant-box ' + (cur.opaque ? 'original' : v)}>
              <img src={logoImageUrl(cur, cur.opaque ? 'original' : v)} alt={t('The {version} version', { version: versionName(v) })} />
            </span>
            <figcaption>
              {versionName(v)}
              {own.has(v) && <span className="muted"> · {t('your own')}</span>}
            </figcaption>
            <span className="ed-art-btns">
              <Button size="sm" disabled={busy} onClick={() => files[v].current?.click()}>{own.has(v) ? t('Replace yours') : t('Upload your own')}</Button>
              {own.has(v) && <Button size="sm" variant="ghost" disabled={busy} onClick={() => void remove(v)}>{t('Use the drawn one')}</Button>}
            </span>
            <input ref={files[v]} hidden type="file" accept="image/png,image/jpeg,image/webp,image/gif" aria-label={t('Upload your own {version} version', { version: versionName(v) })} onChange={(e) => { upload(v, e.target.files?.[0]); e.target.value = '' }} />
          </figure>
        ))}
      </div>
      {cur.opaque && draw !== 'colour' && <p className="muted" role="status">{t('This logo has a background of its own that can’t be taken off, so it’s shown in its own colours on a plate.')}</p>}
      <Segmented<LogoDraw> label={t('How to draw the white and dark versions')} value={draw} onChange={(d) => void setDrawing(d, cut)}
        options={LOGO_DRAWS.map((d) => ({ value: d.value, label: tx(d.label), disabled: busy }))} />
      <p className="muted" role="status">{drawHint(draw)}</p>
      {cuts && (
        <label className="ed-logo-cut">
          <span>{t('Detail to cut out')}</span>
          <input type="range" min={5} max={60} step={1} value={cut} disabled={busy}
            aria-valuetext={t('{n} percent: colours at least this different are cut', { n: cut })}
            onChange={(e) => setCut(Number(e.target.value))}
            onPointerUp={() => void setDrawing(draw, cut)} onKeyUp={() => void setDrawing(draw, cut)} />
          <span className="muted">{cut < DEFAULT_CUT ? t('Finer: fainter differences are cut too') : cut > DEFAULT_CUT ? t('Coarser: only strong differences are cut') : t('The usual')}</span>
          {cut !== DEFAULT_CUT && <Button size="sm" variant="ghost" disabled={busy} onClick={() => { setCut(DEFAULT_CUT); void setDrawing(draw, DEFAULT_CUT) }}>{t('Back to the usual')}</Button>}
        </label>
      )}
      {err && <div className="error" role="alert">{err}</div>}
    </section>
  )
}
