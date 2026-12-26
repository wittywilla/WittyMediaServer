// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The modules' menu entries, for telling which addresses belong inside Settings, and the redirect there from the
// address a page had before.

import { useContext, type ReactNode } from 'react'
import { Navigate } from 'react-router-dom'
import { readModuleMenus, type ModuleMenu } from '../../settings/moduleMenus'
import { useChanges } from '../../events'
import { useReload } from '../../forms'
import { useMe, useSession } from '../../session'
import type { Http } from '../../api/http'
import { Spinner } from '../../ui/parts'
import { ownerOf, settingsAddress } from './inside'
import { inMainMenu, MainMenu } from './mainMenu'

// The last list read, so that going from page to page doesn't wait for it again.
const last = new WeakMap<Http, ModuleMenu[]>()

/** Undefined until known; without the list, none. */
export function useMenus(): ModuleMenu[] | undefined {
  const { http } = useSession()
  const read = useReload(() => readModuleMenus(http).then((m) => { last.set(http, m); return m }))
  useChanges(['module'], read.reload)
  return read.value ?? last.get(http) ?? (read.failed ? [] : undefined)
}

/** A server page at an address of its own: one of the account or admin menu goes to Settings, any other is `children`.
 * A page the main menu leads to is the main menu's and stays, though Settings may show it too. */
export function Moved({ page, search, children }: { page: string; search: string; children: ReactNode }) {
  const me = useMe()
  const menus = useMenus()
  const main = useContext(MainMenu)
  if (!menus || !main) return <Spinner />
  const root = ownerOf(page, menus, me.role)
  return root && !inMainMenu(main, root) ? <Navigate replace to={settingsAddress(page, root, search)} /> : <>{children}</>
}
