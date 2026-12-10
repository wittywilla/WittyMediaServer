// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The logos WittyTV draws for library channels with none of their own (internal/channels/
// madelogo): one-colour SVG stencils on a transparent background, white on dark screens and
// dark on light ones, like the downloaded logos' variants. The server picks the design and
// whether the channel's name is in it (WittyTV's settings), so every app shows the same one.

export type MadeVariant = 'white' | 'dark' | 'colour'

// The picture's address for a screen (before mediaUrl), from the `made` address the guide or tune gives.
export function madeLogoUrl(made: string | undefined, on: 'dark' | 'light', variant?: MadeVariant): string {
  if (!made || !made.startsWith('/api/channels/')) return ''
  const v = variant ?? (on === 'dark' ? 'white' : 'dark')
  return made + (made.includes('?') ? '&' : '?') + 'variant=' + v
}
