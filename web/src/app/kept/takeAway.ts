// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { t } from '../../i18n'
import { ask } from '../../ui/Overlay'
import { remove } from './keeper'
import type { Kept } from './model.ts'

/** Takes a download off this device; one that is all here only when the person is sure. */
export async function takeAway(k: Kept): Promise<boolean> {
  if (k.state === 'ready' && !await ask({ title: t('Remove this download?'), body: t('“{title}” stays on your server. Only the copy on this device goes.', { title: k.title }), confirm: t('Remove'), danger: true })) return false
  await remove(k.key)
  return true
}
