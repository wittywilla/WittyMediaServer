// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The bell in the app's frame. It is an entry at the far end of the menu, so that witty-screens places it, draws it and
// gives it focus as it does the other icons there, on a computer, a phone and a television. The number of unread ones is
// laid over it, and said in its name; where the bell is behind More, More carries them.
import { num, tn } from '../../i18n'
import type { Badge } from '../../sdui/frame/FrameView'
import type { Scene } from '../../sdui/frame/scene'
import type { Menu, MenuEntry } from '../../sdui/screens'
import { useUnread } from './store'
import './bell.css'

const ID = 'notifications'

/** The menu with the bell before Settings, unless the server's menu brings its own. */
export function withBell(menu: Menu, label: string): Menu {
  if (menu.items.some((e) => e.id === ID || e.route === '/notifications')) return menu
  const bell: MenuEntry = { id: ID, label, icon: 'notifications', kind: 'page', page: ID, route: '/notifications', placement: 'end' }
  const at = menu.items.findIndex((e) => e.id === 'settings')
  const items = [...menu.items]
  items.splice(at < 0 ? items.length : at, 0, bell)
  return { ...menu, items }
}

export function useBellBadges(scene: Scene | null): Record<string, Badge> | undefined {
  const unread = useUnread()
  if (!unread || !scene) return undefined
  const node = [ID, 'more'].find((n) => scene.access.some((a) => a.node === n))
  const entry = node && scene.access.find((a) => a.node === node)
  if (!node || !entry) return undefined
  const name = tn('{name}, {n} unread notification', '{name}, {n} unread notifications', unread, { name: entry.label ?? '', n: num(unread) })
  return { [node]: { count: unread > 99 ? num(99) + '+' : num(unread), name } }
}
