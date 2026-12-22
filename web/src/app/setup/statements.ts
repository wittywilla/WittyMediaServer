// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Whether every statement the server wants accepted was ticked (statements.test.mjs). One this app has no words for
// can't have been read, so it can't be accepted here.

export const allTicked = (wanted: string[], ticked: string[], words: Record<string, string>): boolean =>
  wanted.length > 0 && wanted.every((id) => Object.hasOwn(words, id) && ticked.includes(id))
