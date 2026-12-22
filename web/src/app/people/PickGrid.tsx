// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A grid of ticks for genres or tags, with a box for one the libraries don't have yet.

import { useState } from 'react'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input } from '../../ui/Field'
import { Tick } from '../ui/parts'
import { isPicked, offered, picked } from './picks.ts'

export function PickGrid({ label, addLabel, known, chosen, set, error }: { label: string; addLabel: string; known: string[]; chosen: string[]; set: (now: string[]) => void; error?: string }) {
  const [typed, setTyped] = useState('')
  const add = () => { set(picked(chosen, typed, true)); setTyped('') }
  const all = offered(known, chosen)
  return (
    <>
      {all.length > 0 && (
        <div className="app-ticks" role="group" aria-label={label}>
          {all.map((name) => <Tick key={name} checked={isPicked(chosen, name)} title={name} onChange={(on) => set(picked(chosen, name, on))} />)}
        </div>
      )}
      <div className="app-actions">
        <Field label={addLabel} error={error}>
          <Input value={typed} maxLength={100} onChange={(e) => setTyped(e.target.value)} onKeyDown={(e) => { if (e.key === 'Enter') { e.preventDefault(); add() } }} />
        </Field>
        <Button size="sm" disabled={!typed.trim()} onClick={add}>{t('Add')}</Button>
      </div>
    </>
  )
}
