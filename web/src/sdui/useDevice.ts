// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// This window as a server-driven page needs it (device.ts describes it): both apps ask for pages with it.
import { useEffect, useState } from 'react'
import { language, useLanguage } from '../i18n'
import { getTvMode, useTvMode } from '../tvmode/mode'
import { describe, deviceKey, deviceName, localeFor, type Device } from './device'

function facts() {
  const mq = (q: string) => { try { return window.matchMedia(q).matches } catch { return false } }
  const shell = typeof (window as unknown as { wittyClient?: { moonlight?: unknown } }).wittyClient?.moonlight === 'object'
  return {
    width: window.innerWidth, height: window.innerHeight, tvMode: getTvMode(), desktopShell: shell,
    touch: mq('(pointer: coarse)') || navigator.maxTouchPoints > 0, pointer: mq('(any-pointer: fine)'),
    reducedMotion: mq('(prefers-reduced-motion: reduce)'), hdr: mq('(dynamic-range: high)'),
    locale: localeFor(language(), navigator.languages?.length ? navigator.languages : [navigator.language || '']), uhd: window.screen.width * (window.devicePixelRatio || 1) >= 3800,
  }
}

// useDevice: what this window is, kept the same object until something a page depends
// on changes (TV mode, the breakpoint, reduced motion), so a page isn't asked for again
// on every pixel of a resize.
let name = ''
const ownName = () => (name ||= deviceName(facts().desktopShell, typeof localStorage === 'undefined' ? null : localStorage, () => Math.random().toString(36).slice(2) + Math.random().toString(36).slice(2)))
// This window as the server's look needs it, outside React (theme.ts asks for the look with it).
export const currentDevice = (): Device => describe(facts(), ownName())

export function useDevice(): Device {
  const tv = useTvMode()
  const lang = useLanguage()
  const [device, setDevice] = useState<Device>(() => describe(facts(), ownName()))
  useEffect(() => {
    let timer = 0
    const check = () => {
      const next = describe(facts(), ownName())
      setDevice((was) => (deviceKey(was, Number(was.viewport?.split('x')[0]) || 0) === deviceKey(next, window.innerWidth) ? was : next))
    }
    check()
    const later = () => { window.clearTimeout(timer); timer = window.setTimeout(check, 200) }
    window.addEventListener('resize', later)
    const mq = window.matchMedia('(prefers-reduced-motion: reduce)')
    mq.addEventListener('change', check)
    return () => { window.clearTimeout(timer); window.removeEventListener('resize', later); mq.removeEventListener('change', check) }
  }, [tv, lang])
  return device
}
