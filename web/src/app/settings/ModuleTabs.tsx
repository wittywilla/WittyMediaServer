// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The top of every page of one module: its own page and its others, as tabs.
import { useEffect, useRef } from 'react'
import { Link, useLocation } from 'react-router-dom'
import { t } from '../../i18n'
import { useMe } from '../session'
import { moduleHome, moduleLinks, type ModuleHere } from './places'

export function ModuleTabs({ module }: { module: ModuleHere }) {
  const me = useMe()
  const { pathname } = useLocation()
  const home = moduleHome(module.id)
  const pages = moduleLinks(module, me.role).filter((l) => l.to)
  // The open tab is in sight, however far along the row it is.
  const row = useRef<HTMLElement>(null)
  useEffect(() => { row.current?.querySelector('.on')?.scrollIntoView({ block: 'nearest', inline: 'nearest' }) }, [pathname, pages.length])
  if (!pages.length) return null
  // The longest address wins: a page under another's is its own tab.
  const open = [home, ...pages.map((p) => p.to)].filter((to) => pathname === to || pathname.startsWith(to + '/')).sort((a, b) => b.length - a.length)[0]
  const tab = (to: string, title: string) => <Link key={to} to={to} className={to === open ? 'on' : undefined} aria-current={to === open ? 'page' : undefined}><bdi>{title}</bdi></Link>
  return (
    <nav ref={row} className="mod-tabs" aria-label={module.name}>
      {/* Not "Overview": a module's own page may well begin with a heading of that name. */}
      {tab(home, t('Settings'))}
      {pages.map((p) => tab(p.to, p.title))}
    </nav>
  )
}
