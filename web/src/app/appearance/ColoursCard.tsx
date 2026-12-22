// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Colours set over whatever theme is worn, for oneself or (an administrator) for everyone, everywhere or on one
// module's pages.

import { useState } from 'react'
import { t, tn } from '../../i18n'
import { Button } from '../../ui/Button'
import { Segmented } from '../../ui/Choice'
import { Input, Select } from '../../ui/Field'
import { Notice } from '../../ui/Notice'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { getColours, resetColours, setColours, type ColoursSet } from '../api/client.generated'
import { useChanges } from '../events'
import { useReload } from '../forms'
import { useSession } from '../session'
import { TvPart } from '../tv/OnAComputer'
import { LoadFailed, Row, Section, Spinner } from '../ui/parts'
import { why } from '../words'
import { paletteOf, SEEDS, WORKED, type Palette } from './model.ts'
import { colourName } from './shared'

export function ColoursCard({ modules, palette, admin }: { modules: string[]; palette: Palette; admin: boolean }) {
  const [who, setWho] = useState<'me' | 'everyone'>('me')
  const [module, setModule] = useState('')
  return (
    <Section id="colours" title={t('Colours over the theme')} desc={t('Change single colours of whatever theme is worn.')}>
      {admin && (
        <Row label={t('For')}>
          <Segmented label={t('For')} value={who} onChange={setWho} options={[{ value: 'me', label: t('Me') }, { value: 'everyone', label: t('Everyone') }]} />
        </Row>
      )}
      {modules.length > 0 && (
        <Row label={t('Where')}>
          <Select value={module} onChange={(e) => setModule(e.target.value)} options={[{ value: '', label: t('The whole app') }, ...modules.map((m) => ({ value: m, label: m }))]} />
        </Row>
      )}
      <TvPart id={who === 'me' ? 'appearance.personal-colours' : 'appearance.engine-colours'}>
        <Editor key={who + '/' + module} who={who} module={module} palette={palette} />
      </TvPart>
    </Section>
  )
}

function Editor({ who, module, palette }: { who: 'me' | 'everyone'; module: string; palette: Palette }) {
  const { http } = useSession()
  const query = { for: who, ...(module ? { module } : {}) }
  const { value, failed, reload } = useReload(() => getColours(http, query))
  useChanges(['me', 'server'], reload)
  const [draft, setDraft] = useState<Palette | null>(null)
  const [warnings, setWarnings] = useState<ColoursSet['warnings']>([])
  const [busy, setBusy] = useState(false)
  if (failed && !value) return <LoadFailed what={t('Your colours')} why={why(failed)} retry={reload} />
  if (!value) return <Spinner />
  const saved = paletteOf(value.colours)
  const now = draft ?? saved
  const dirty = draft !== null && JSON.stringify(draft) !== JSON.stringify(saved)
  const set = (token: string, colour: string | null) => {
    const next = { ...now }
    if (colour === null) delete next[token]; else next[token] = colour
    setDraft(next)
  }
  const save = async () => {
    setBusy(true)
    try {
      const done = await setColours(http, { colours: now }, query)
      setWarnings(done.warnings); setDraft(null); reload(); toast(t('Saved'), { tone: 'ok' })
    } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(false) }
  }
  const clear = async () => {
    if (!await ask({ title: t('Take these colours away?'), body: t('The theme’s own colours are used again.'), confirm: t('Take away'), danger: true })) return
    try { await resetColours(http, query); setDraft(null); setWarnings([]); reload() } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  return (
    <>
      <ul className="ap-colours">
        {[...SEEDS, ...WORKED].map((token) => {
          const on = token in now
          return (
            <li key={token}>
              <label><input type="checkbox" checked={on} onChange={(e) => set(token, e.target.checked ? (palette[token] ?? '#808080').slice(0, 7) : null)} /> {colourName(token)}</label>
              {on && <Input type="color" className="theme-colour" aria-label={t('{name}: colour', { name: colourName(token) })} value={now[token].slice(0, 7)} onChange={(e) => set(token, e.target.value)} />}
            </li>
          )
        })}
      </ul>
      {warnings.length > 0 && (
        <Notice tone="warn" title={tn('{count} kind of text is hard to read', '{count} kinds of text are hard to read', warnings.length)}>
          <ul>{warnings.map((w, i) => <li key={i}>{t('{text} on {surface}: {ratio} to 1, needs {need}.', { text: colourName(String(w.text)), surface: colourName(String(w.surface)), ratio: Number(w.ratio), need: Number(w.need) })}</li>)}</ul>
        </Notice>
      )}
      <div className="panel-actions">
        <Button variant="primary" busy={busy} disabled={!dirty} onClick={() => void save()}>{t('Save colours')}</Button>
        <Button variant="ghost" disabled={!dirty} onClick={() => setDraft(null)}>{t('Discard')}</Button>
        <Button variant="ghost" disabled={!Object.keys(saved).length} onClick={() => void clear()}>{t('Take all away')}</Button>
      </div>
    </>
  )
}
