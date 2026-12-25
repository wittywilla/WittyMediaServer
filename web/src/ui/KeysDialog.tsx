// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The one list of keys, the same in the video player, the music player and everywhere else: "?" opens it.
import { t, tk, tx } from '../i18n'
import { Dialog } from './Overlay'
import './keys-dialog.css'

export type Keys = [string, string][]

/** What answers on every page, under a player's own. */
const EVERYWHERE: Keys = [
  [tk('/ or Ctrl+K'), tk('Search')],
  [tk('Arrows'), tk('Move around')],
  [tk('Enter'), tk('Choose')],
  [tk('Esc'), tk('Back, or close a window')],
  ['.', tk('Options for what is in focus')],
  ['Ctrl+[ Ctrl+]', tk('Previous or next tab')],
  ['F6', tk('Jump between the bar, the page and its controls')],
  ['?', tk('This list')],
]
const GRID: Keys = [
  [tk('Space'), tk('Choose a title')],
  [tk('Shift+Arrows'), tk('Choose several in a row')],
  ['Ctrl+A', tk('Choose all')],
]

export default function KeysDialog({ keys, grid, onClose }: { keys?: Keys; grid?: boolean; onClose: () => void }) {
  const list = (rows: Keys) => <dl className="keys-list">{rows.map(([k, what]) => <div key={k}><dt><kbd>{tx(k)}</kbd></dt><dd>{tx(what)}</dd></div>)}</dl>
  return (
    <Dialog title={t('Keyboard shortcuts')} onClose={onClose}>
      {list(keys ?? EVERYWHERE)}
      {!keys && grid && <><h3 className="keys-head">{t('In a library')}</h3>{list(GRID)}</>}
      <p className="keys-note">{t('Game controllers and TV remotes work too: the D-pad moves, A or OK chooses, B goes back.')}</p>
    </Dialog>
  )
}
