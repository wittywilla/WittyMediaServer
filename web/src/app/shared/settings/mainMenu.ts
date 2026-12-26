// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The pages the main menu leads to, for telling them from Settings' own: the frame says, undefined until it knows.

import { createContext } from 'react'

export const MainMenu = createContext<{ page?: string; route: string }[] | undefined>([])

export const inMainMenu = (items: { page?: string; route: string }[], page: string): boolean =>
  items.some((i) => i.page === page || i.route.split('?')[0] === '/page/' + encodeURIComponent(page))
