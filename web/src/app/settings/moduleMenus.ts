// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What installed modules add to the menus, titles and libraries (`extends.menus` and `extends.actions` in their
// manifests). Which modules there are and what their entries are called comes only from the server: the app names none.

import type { Http } from '../api/http'
import { listModuleActions, listModuleMenus, type ModuleAction, type ModuleMenu } from '../api/client.generated'

export type { ModuleMenu }

export const readModuleMenus = (http: Http): Promise<ModuleMenu[]> => listModuleMenus(http).then((l) => l.menus)
export const readModuleActions = (http: Http): Promise<ModuleAction[]> => listModuleActions(http).then((l) => l.actions)
