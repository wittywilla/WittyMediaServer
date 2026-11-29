// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { NavLink } from 'react-router-dom'
import { t, tx } from '../i18n'
import { IconMenu } from '../icons'
import { YouTab } from './Account'
import { navIcon, useMenu } from './useNav'

// The bar at the bottom on phones, floating over the page in reach of a thumb. The server's
// menu says which entries are in the bar itself (its primary ones); the rest are behind
// Menu, which opens the side menu.
export function TabBar({ onMenu }: { onMenu: () => void }) {
  const menu = useMenu()
  // You keeps its place at the end, with the profile's picture; Settings is in the menu.
  const bar = menu.all.filter((it) => (it.placement === 'primary' || it.placement === 'end') && it.screen !== 'profiles' && it.screen !== 'settings').slice(0, 4)
  const you = menu.all.some((it) => it.screen === 'profiles')
  return (
    <nav className="tabbar" data-nav-zone="bar" aria-label={t('Main')}>
      {bar.map((it) => <NavLink key={it.id} to={it.to} end={it.end} aria-label={tx(it.label)}>{navIcon(it)}</NavLink>)}
      <button type="button" onClick={onMenu} aria-label={t('Menu')}><IconMenu /></button>
      {you && <YouTab />}
    </nav>
  )
}
