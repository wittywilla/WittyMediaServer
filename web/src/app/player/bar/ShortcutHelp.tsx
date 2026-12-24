// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Every key the video player understands, in one list ("?" or More, Keyboard shortcuts).
import { t, tk, tx } from '../../../i18n'
import { Dialog } from '../../../ui/Overlay'

const KEYS: [string, string][] = [
  [tk('Space or K'), tk('Play or pause')],
  ['← and →', tk('Back 10 seconds, forward 10 seconds')],
  [tk('Page Up and Page Down'), tk('Forward or back a minute (on the timeline)')],
  [tk('Home and End'), tk('The start or the end (on the timeline)')],
  ['↑ and ↓', tk('Volume up or down')],
  ['M', tk('Mute or unmute')],
  ['I', tk('Details of what’s playing')],
  ['Q', tk('Quality: picture size and data')],
  ['< and >', tk('Slower or faster')],
  ['F', tk('Fullscreen')],
  ['W', tk('What did they say?')],
  ['R', tk('Show or hide the remote')],
  [tk('Esc'), tk('Close a window, or shrink the player')],
  ['?', tk('This list')],
]

export function ShortcutHelp({ remote = true, onClose }: { remote?: boolean; onClose: () => void }) {
  return (
    <Dialog title={t('Keyboard shortcuts')} onClose={onClose} className="pb-keys">
      <dl className="pb-key-list">
        {KEYS.filter(([k]) => remote || k !== 'R').map(([k, what]) => <div key={k}><dt><kbd>{tx(k)}</kbd></dt><dd>{tx(what)}</dd></div>)}
      </dl>
      <p className="pb-q-small">{t('Game controllers and TV remotes work too: the D-pad moves, A or OK chooses, B goes back.')}</p>
    </Dialog>
  )
}
