// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A request for a page that failed. Status 0: the server couldn't be reached. Each app's own error is one of these
// (the old shell's ApiError extends it), so the renderer tells them apart by status alone.
export class SduiError extends Error {
  status: number
  data?: unknown
  constructor(status: number, message: string, data?: unknown) { super(message); this.status = status; this.data = data }
}
