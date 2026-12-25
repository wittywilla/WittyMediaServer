// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { t } from '../i18n'
import { IconSettings } from '../icons'
import { Menu } from './Menu'
import './viewGear.css'

/** The quiet gear for a choice about how a page is drawn that is seldom changed: it stands in the top corner at the end
 * of what it changes, and opens a small menu. Arrows pass over it (data-arrows-move); only OK opens it. */
export default function ViewGear<T extends string>({ value, onChange, options, heading, className }: { value: T; onChange: (v: T) => void; options: { value: T; label: string }[]; heading: string; className?: string }) {
  const label = t('Settings for this page')
  return (
    <Menu label={heading} className="view-menu"
      items={[{ kind: 'heading', key: 'heading', label: heading }, ...options.map((o) => ({ key: o.value, label: o.label, checked: o.value === value, onSelect: () => onChange(o.value) }))]}
      trigger={(props) => (
        <button {...props} type="button" className={'view-gear' + (className ? ' ' + className : '')} aria-label={label} title={label} data-arrows-move>
          <IconSettings aria-hidden="true" />
        </button>
      )} />
  )
}
