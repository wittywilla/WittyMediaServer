// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The Dock's "Jump to a letter".

// The letter a title is filed under for "jump to a letter": A to Z, or # for anything else.
export const letterOf = (title: string): string => {
  const c = title.trim().replace(/^(the|a|an)\s+/i, '').charAt(0).toUpperCase()
  return /[A-Z]/.test(c) ? c : '#'
}
