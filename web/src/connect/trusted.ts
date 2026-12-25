// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The page's one trusted types policy (its content policy asks for one): it lets through our own worker and nothing else.

export const WORKER = '/sw.js'

type Policy = { createScriptURL: (url: string) => unknown }
const types = (window as unknown as { trustedTypes?: { createPolicy: (name: string, rules: { createScriptURL: (url: string) => string }) => Policy } }).trustedTypes

const policy = types?.createPolicy('witty', {
  createScriptURL: (url) => { if (url !== WORKER) throw new TypeError('not one of ours'); return url },
})

export const workerUrl = () => (policy ? policy.createScriptURL(WORKER) : WORKER) as string
