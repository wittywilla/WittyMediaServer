// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A long menu says where it is arranged: order, hiding, headings and scrolling are all there already, in Edit layout,
// which nothing near the menu named. The entry is the last under More; a short menu has none.
import type { Menu, MenuEntry } from '../../sdui/screens'

const ID = 'arrange-menu'
/** How many entries make a menu long enough to want arranging. */
const LONG = 12

export function withArrange(menu: Menu, label: string): Menu {
  if (menu.items.length <= LONG || menu.items.some((e) => e.id === ID)) return menu
  const entry: MenuEntry = { id: ID, label, icon: 'filter', kind: 'page', page: ID, route: '/settings/appearance/layout', placement: 'more' }
  return { ...menu, items: [...menu.items, entry] }
}
