// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The modules the settings menu knows of, for the pages beside it. Nothing until they are read.
import { createContext } from 'react'
import type { ModuleHere } from './places'

export const ModulesContext = createContext<ModuleHere[] | undefined>(undefined)
