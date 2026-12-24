// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The look (layout) on this kind of device, on all of one's own, or (an administrator) for everyone.

import { useState } from 'react'
import { t } from '../../i18n'
import { IconLock } from '../../icons'
import { Button, LinkButton } from '../../ui/Button'
import { Segmented } from '../../ui/Choice'
import { LayoutThumb } from '../../ui/LayoutThumb'
import type { WireMap } from '../../ui/layoutSpecs'
import { toast } from '../../ui/Toast'
import { chooseLook, resetLook, type LookList, type RequiredChoice, type ThemeSummary } from '../api/client.generated'
import { useSession } from '../session'
import { Row, Section } from '../ui/parts'
import { why } from '../words'
import { useWires } from './data'
import { chosenAt, DEFAULT_LOOK, effectiveChoice, scopeQuery, type Scope } from './model.ts'
import { colorsOf } from './shared'

export const lockText = (r: RequiredChoice) => {
  const name = r.by || t('an administrator')
  switch (r.scope) {
    case 'everyone': return t('Required by {name} for everyone', { name })
    case 'adults': return t('Required by {name} for adults', { name })
    case 'kids': return t('Required by {name} for kids profiles', { name })
    case 'guests': return t('Required by {name} for guest profiles', { name })
    default: return t('Required by {name}', { name })
  }
}

export function ScopeChoice({ scope, setScope, admin }: { scope: Scope; setScope: (s: Scope) => void; admin: boolean }) {
  return (
    <Row label={t('Choose for')} desc={scope === 'everyone' ? t('What everyone gets until they choose for themselves.') : scope === 'all' ? t('Your own choice on any kind of device without one of its own.') : t('Your own choice on this kind of device (phones, computers, televisions and so on).')}>
      <Segmented<Scope> label={t('Choose for')} value={scope} onChange={setScope} options={[
        { value: 'device', label: t('This kind of device') }, { value: 'all', label: t('All my devices') },
        ...(admin ? [{ value: 'everyone' as Scope, label: t('Everyone') }] : []),
      ]} />
    </Row>
  )
}

export function LookSection({ looks, themes, themeId, formFactor, scope, setScope, admin, reload }: {
  looks: LookList; themes: ThemeSummary[]; themeId: string; formFactor: string; scope: Scope; setScope: (s: Scope) => void; admin: boolean; reload: () => void
}) {
  const { http } = useSession()
  const [busy, setBusy] = useState('')
  const wires = useWires(looks.looks.map((l) => l.id))
  const required = looks.requiredLook
  const here = chosenAt(looks.chosen, scope, formFactor)
  const current = required?.value ?? (here?.look || (scope === 'everyone' ? DEFAULT_LOOK : effectiveChoice(looks.chosen, formFactor)?.look ?? DEFAULT_LOOK))
  const colors = colorsOf(themes.find((x) => x.id === themeId))
  const run = async (what: string, call: () => Promise<void>, said: string) => {
    setBusy(what)
    try { await call(); reload(); toast(said, { tone: 'ok' }) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy('') }
  }
  return (
    <Section id="look" title={t('Look')} desc={required ? <><IconLock /> {lockText(required)}.</> : t('Where the menu is, how pages are drawn, and their finish and type.')}
      actions={<LinkButton to="/settings/appearance/layout">{t('Edit layout…')}</LinkButton>}>
      <ScopeChoice scope={scope} setScope={setScope} admin={admin} />
      <div className="ap-looks" role="radiogroup" aria-label={t('Looks')}>
        {looks.looks.map((l) => {
          const on = l.id === current
          return (
            <button key={l.id} type="button" role="radio" aria-checked={on} className={'layout-opt' + (on ? ' on' : '')} disabled={!!busy || !!required || !l.allowed}
              onClick={() => void run(l.id, () => chooseLook(http, { look: l.id, ...(here?.theme ? { theme: here.theme } : {}), ...scopeQuery(scope, formFactor) }), t('Look: {look}', { look: l.name }))}>
              <LayoutThumb wire={wires[l.id] as WireMap | undefined} formFactor={formFactor as keyof WireMap} colours={{ bg: colors.bg, surface: colors.bg2, accent: colors.accent }} />
              <b>{l.name}</b>
              <span className="muted">{!l.allowed && !required ? t('Not offered on this server') : l.tagline}</span>
            </button>
          )
        })}
      </div>
      {!required && (
        <Row label={scope === 'everyone' ? t('Server’s usual look') : t('Follow the server’s')} desc={here ? (scope === 'everyone' ? t('Forget the look and theme chosen for everyone.') : t('Forget your own look and theme here and follow the server’s.')) : t('Nothing is chosen here.')}>
          <Button size="sm" variant="ghost" disabled={!here || !!busy} onClick={() => void run('reset', () => resetLook(http, scopeQuery(scope, formFactor)), t('Put back'))}>{t('Put back')}</Button>
        </Row>
      )}
    </Section>
  )
}
