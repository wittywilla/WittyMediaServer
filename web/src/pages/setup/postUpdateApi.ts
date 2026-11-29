// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { api } from '../../api'
import type { PostUpdateView } from './postUpdateModel'

// Post-update setup's requests (internal/server/post_update.go).
export const loadPostUpdate = () => api.get<PostUpdateView>('/setup/post-update')
export const finishPostUpdate = () => api.post<PostUpdateView>('/setup/post-update/finish', {})
export const loadWhatsNewHidden = () => api.get<{ hidden: boolean }>('/me/whatsnew').then((r) => r.hidden)
export const saveWhatsNewHidden = (hidden: boolean) => api.put<{ hidden: boolean }>('/me/whatsnew', { hidden })
// Remove keeps the module's data (no ?keepData=0): installing it again picks it up.
export const removeModule = (id: string) => api.post(`/modules/${encodeURIComponent(id)}/remove`)
