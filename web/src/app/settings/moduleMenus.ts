// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The entries installed modules declare for the menus (`extends.menus` in their manifests). Which modules there are and
// what their pages are called comes only from here: the app names none. The contract has no route that tells them yet;
// when it does, set readModuleMenus to the generated function.

import type { Http } from '../api/http'

export type ModuleMenu = {
  module: string
  menu: 'admin' | 'account' | (string & {})
  id: string
  label: string
  /** For administrators only. */
  admin?: boolean
  run: { page?: string; view?: string }
}

export const readModuleMenus: ((http: Http) => Promise<ModuleMenu[]>) | undefined = undefined as ((http: Http) => Promise<ModuleMenu[]>) | undefined
