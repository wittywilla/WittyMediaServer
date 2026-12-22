// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What an account's own limits say, for showing. Fails closed: a value that is missing or isn't known is not allowed.

export type LiveTv = { liveTv: boolean; tunerChannels: boolean; libraryChannels: boolean }

export function liveTvOf(features: object | undefined): LiveTv {
  const f = (features ?? {}) as Partial<Record<keyof LiveTv, unknown>>
  const liveTv = f.liveTv === true
  return { liveTv, tunerChannels: liveTv && f.tunerChannels === true, libraryChannels: liveTv && f.libraryChannels === true }
}
