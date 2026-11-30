// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { api } from '../../api'
import type { PostUpdateView } from './postUpdateModel'

// Post-update setup's requests (internal/server/post_update.go).
export const loadPostUpdate = () => api.get<PostUpdateView>('/setup/post-update')
export const finishPostUpdate = () => api.post<PostUpdateView>('/setup/post-update/finish', {})
// Look at the catalogue now (the server reuses a look younger than a minute).
export const checkCatalogue = () => api.post<unknown>('/modules/check')
export const loadWhatsNewHidden = () => api.get<{ hidden: boolean }>('/me/whatsnew').then((r) => r.hidden)
export const saveWhatsNewHidden = (hidden: boolean) => api.put<{ hidden: boolean }>('/me/whatsnew', { hidden })
// Remove keeps the module's data: installing it again picks it up. A library that needs it doesn't stop it there (the
// step must never leave an admin stuck); kept names the libraries left waiting for it.
// Keep it off for now: a module with no version for this server yet stays turned off and no longer holds setup up.
export const keepModuleOff = (id: string) => api.post<PostUpdateView>(`/setup/post-update/modules/${encodeURIComponent(id)}/keep-off`)
export const removeModule = (id: string) => api.post<{ kept?: string[] }>(`/setup/post-update/modules/${encodeURIComponent(id)}/remove`).then((r) => r.kept || [])
