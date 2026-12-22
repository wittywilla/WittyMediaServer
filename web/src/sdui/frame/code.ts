// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// witty-screens in the browser (its WebAssembly build, scripts/frame-wasm.mjs), loaded once: the app's frame draws with
// it, and a guide asks it for its look's colours and proportions.

import { lettersReady } from './inputs'
import { makeLoader } from './load'

export type Pkg = typeof import('./pkg/witty_screens.js')

let here: Pkg | null = null
export const frameCode = makeLoader<Pkg>(() => Promise.all([import('./pkg/witty_screens.js'), lettersReady()]).then(async ([pkg]) => { await pkg.default(); here = pkg; return pkg }))
/** The code, when it is here already. */
export const loadedCode = () => here
