// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Appearance and the pages below it: the theme maker and the layout editor. They come when they are opened.
import { lazy } from 'react'
import { Route, Routes } from 'react-router-dom'
import { NotFound } from '../ui/parts'

const Appearance = lazy(() => import('../appearance/Appearance').then((m) => ({ default: m.Appearance })))
const ThemeMaker = lazy(() => import('../appearance/ThemeMaker').then((m) => ({ default: m.ThemeMaker })))
const LayoutEditor = lazy(() => import('../appearance/LayoutEditor').then((m) => ({ default: m.LayoutEditor })))

export function AppearanceArea() {
  return (
    <Routes>
      <Route path="appearance" element={<Appearance />} />
      <Route path="appearance/theme/:themeId" element={<ThemeMaker />} />
      <Route path="appearance/layout" element={<LayoutEditor />} />
      <Route path="*" element={<NotFound />} />
    </Routes>
  )
}
