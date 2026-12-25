// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Every key the video player understands, in one list ("?" or More, Keyboard shortcuts).
import { tk } from '../../../i18n'
import KeysDialog from '../../../ui/KeysDialog'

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
  return <KeysDialog keys={KEYS.filter(([k]) => remote || k !== 'R')} onClose={onClose} />
}
