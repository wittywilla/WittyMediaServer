// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Where the file manager is offered, in one place so that a platform can be held back or let in by changing one line:
// all of it on a computer (the web, the desktop apps), a plainer one on phones and tablets, and none where it is driven
// from a sofa or in a headset.

import { getTvMode, tvClient } from '../../tvmode/mode'

export type FilesLevel = 'full' | 'simple' | 'none'

const HELD_BACK = /OculusBrowser|Quest|PicoBrowser|PlayStation|Xbox|Tesla|CrKey|AFT[A-Z]/

export function filesLevel(): FilesLevel {
  if (getTvMode() || tvClient() === 'tvDevice' || HELD_BACK.test(navigator.userAgent)) return 'none'
  return matchMedia('(pointer: coarse), (max-width: 760px)').matches ? 'simple' : 'full'
}
