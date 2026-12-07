// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useState } from 'react'
import { Dialog } from './Overlay'
import { HELP_EVENT } from './KeyHelp.event'
import { legend, type InputKind } from './inputModel'
import { useInput } from './useInput'
import { useTvMode } from '../tvmode/mode'
import { t, tk, tx } from '../i18n'
import { Switch } from './Field'
import { toast } from './Toast'
import { useKeyLegendShown } from './keyLegendPref'

// The help for the keys, asked for with ? (or Back and Start together on a pad). It lists the one input model for
// the input in use, and the keyboard's own shortcuts besides when a keyboard is there.

const KEYBOARD_EXTRA: [string, string][] = [
  [tk('/ or Ctrl+K'), tk('Search')], [tk('Ctrl+[ and Ctrl+]'), tk('Previous and next tab')], [tk('.  or Shift+F10'), tk('Options for the thing in focus')],
  ['Ctrl+Shift+L', tk('Edit the layout')], ['F6', tk('Next area: page, controls, menu')], [tk('Page Up and Page Down'), tk('Page through a long list')], [tk('Home'), tk('Jump to the top')], [tk('Esc or Backspace'), tk('Back')],
]

export function KeyHelp() {
  const [open, setOpen] = useState(false)
  const { kind, family } = useInput()
  const tv = useTvMode()
  const [legendShown, setLegendShown] = useKeyLegendShown()
  useEffect(() => {
    const on = () => setOpen((o) => !o)
    window.addEventListener(HELP_EVENT, on)
    return () => window.removeEventListener(HELP_EVENT, on)
  }, [])
  if (!open) return null
  // On a TV the remote's keys stand in for a keyboard's (which a TV doesn't show, though its keys still work).
  const shown: InputKind = tv ? (kind === 'pad' ? 'pad' : 'remote') : kind === 'touch' ? 'keys' : kind
  const items = legend(shown, family, { scope: 'list' })
  return (
    <Dialog title={t('Keys')} size="sm" onClose={() => setOpen(false)} className="key-help">
      <dl className="key-help-list">
        {items.map((i) => <div key={i.action}><dt><kbd>{tx(i.glyph)}</kbd></dt><dd>{tx(i.label)}</dd></div>)}
        {shown === 'keys' && KEYBOARD_EXTRA.map(([k, v]) => <div key={k}><dt><kbd>{tx(k)}</kbd></dt><dd>{tx(v)}</dd></div>)}
      </dl>
      {!tv && (
        <div className="key-help-legend">
          <span id="key-help-legend-label">{t('Show the keys along the bottom of the screen')}</span>
          <Switch labelledBy="key-help-legend-label" checked={legendShown} onChange={(on) => setLegendShown(on).catch(() => toast(t('Could not save that'), { tone: 'danger' }))} />
        </div>
      )}
    </Dialog>
  )
}
