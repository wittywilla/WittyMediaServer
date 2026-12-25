// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Set at build time by vite.config.ts.
declare const __PDF_ASSETS__: string

// Every offered language, worked out from the message files as the app is built (scripts/vite-languages.mjs).
declare module 'virtual:languages' {
  const languages: Record<string, { own: string; english: string; done: number; partly: string; choose: string; word: string }>
  export default languages
}
