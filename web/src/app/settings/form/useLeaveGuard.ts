// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect } from 'react'
import { useNavigate } from 'react-router-dom'
import { t } from '../../../i18n'
import { ask } from '../../../ui/Overlay'

/**
 * While something is unsaved: the browser asks before the tab is closed or reloaded, and a link to another page of the
 * app asks first. The app's router can't hold a step back, so the browser's own Back is not asked about.
 */
export function useLeaveGuard(dirty: boolean) {
  const navigate = useNavigate()
  useEffect(() => {
    if (!dirty) return
    const unload = (e: BeforeUnloadEvent) => { e.preventDefault(); e.returnValue = '' }
    const click = (e: MouseEvent) => {
      if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return
      const a = (e.target as Element | null)?.closest?.('a[href]') as HTMLAnchorElement | null
      if (!a || a.target === '_blank' || a.hasAttribute('download') || a.origin !== window.location.origin || a.pathname === window.location.pathname) return
      e.preventDefault()
      e.stopPropagation()
      const to = a.pathname + a.search + a.hash
      void ask({ title: t('Leave without saving?'), body: t('Your changes on this page will be lost.'), confirm: t('Leave'), cancel: t('Stay'), danger: true })
        .then((yes) => { if (yes) navigate(to) })
    }
    window.addEventListener('beforeunload', unload)
    document.addEventListener('click', click, true)
    return () => { window.removeEventListener('beforeunload', unload); document.removeEventListener('click', click, true) }
  }, [dirty, navigate])
}
