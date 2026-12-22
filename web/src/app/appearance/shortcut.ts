// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Ctrl+Shift+L (ui/shortcuts.ts says it as an event) opens the layout editor. The frame mounts this once.

import { useEffect } from 'react'
import { useNavigate } from 'react-router-dom'

export function useLayoutShortcut() {
  const go = useNavigate()
  useEffect(() => {
    const open = () => void go('/settings/appearance/layout')
    window.addEventListener('wms:layout-editor', open)
    return () => window.removeEventListener('wms:layout-editor', open)
  }, [go])
}
