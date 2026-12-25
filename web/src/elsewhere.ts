// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Whether this app runs on the Connect page, reaching a server from elsewhere (src/connect) rather than being served
// by that server. Set once, before the app loads.

let on = false

export const elsewhere = () => on
export const setElsewhere = () => { on = true }
