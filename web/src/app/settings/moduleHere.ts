// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the menu's Modules group is made of: the installed modules, what each is called, what it has to set and which
// pages it declares. Everything comes from the server; the app names no module.

import type { Http } from '../api/http'
import { getModuleSettings, listModules, listViews, type ModuleSettingsScope } from '../api/client.generated'
import { readModuleMenus, type ModuleMenu } from './moduleMenus'
import { formOf } from './modules/schema.ts'
import type { ModuleHere } from './places'

// What a version of a module lets one set doesn't change, so it is asked once.
const asked = new WeakMap<Http, Map<string, Promise<string[]>>>()

function setsOf(http: Http, id: string, version: string, scope: ModuleSettingsScope): Promise<string[]> {
  const known = asked.get(http) ?? new Map<string, Promise<string[]>>()
  asked.set(http, known)
  const key = `${id} ${version} ${scope}`
  let found = known.get(key)
  if (!found) {
    found = getModuleSettings(http, id, { scope }).then((s) => formOf(s.page).flatMap((p) => p.groups).flatMap((g) => g.rows).map((r) => r.title))
    known.set(key, found)
    // One that couldn't be read is asked again next time.
    found.catch(() => known.delete(key))
  }
  return found.catch(() => [])
}

export async function readModules(http: Http, admin: boolean): Promise<ModuleHere[]> {
  // Only administrators may list every module; everyone else learns of the ones that bring views or menu entries.
  const [views, all, menus] = await Promise.all([listViews(http), admin ? listModules(http) : undefined,
    // Without them the modules keep their settings.
    readModuleMenus(http).catch((): ModuleMenu[] => [])])
  const viewsOf = new Map(views.modules.map((v) => [v.module, v]))
  const listed = all
    ? all.modules.map((m) => ({ id: m.id, name: m.name, summary: m.summary, version: m.version, off: !m.enabled }))
    : [...new Set([...viewsOf.keys(), ...menus.map((m) => m.module)])].map((id) => ({ id, name: viewsOf.get(id)?.name ?? menus.find((m) => m.module === id)?.label ?? id, summary: '', version: '', off: false }))
  const scopes: ModuleSettingsScope[] = admin ? ['server', 'person'] : ['person']
  return Promise.all(listed.map(async (m): Promise<ModuleHere> => ({
    ...m,
    pages: viewsOf.get(m.id)?.views.filter((v) => v.display === 'page').map((v) => ({ name: v.name, title: v.title || v.name })) ?? [],
    menus: menus.filter((e) => e.module === m.id),
    sets: [...new Set((await Promise.all(scopes.map((s) => setsOf(http, m.id, m.version, s)))).flat())],
  })))
}
