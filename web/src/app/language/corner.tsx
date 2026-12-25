// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { lazy, Suspense } from 'react'

// The globe with the language's name, loaded with its style only where it is shown. A page that says something went
// wrong must not fail over it: if it can't be fetched, there is none.
const none: typeof import('./Globe').default = () => <></>
const Globe = lazy(() => import('./Globe').catch(() => ({ default: none })))

/** The way to another language: in the page's top corner, or `inline` where it is put. */
export function LanguageGlobe({ inline }: { inline?: boolean }) {
  return <Suspense fallback={null}><Globe inline={inline} /></Suspense>
}
