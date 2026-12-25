// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { Fragment, StrictMode, type ReactNode } from 'react'
import { createRoot } from 'react-dom/client'
// The old app's styles, in its order: these two come first so that styles.css has the last word over them.
import './shared/setup/setup.css'
import './shared/pair.css'
import '../styles.css'
import '../design2.css'
import '../finish.css'
import '../bidi.css'
import '../oobe.css'
import '../shell.css'
import '../ui/ui.css'
import '../components/standalone.css'
import './shared/settings/parental.css'
import './app.css'
import '../tvmode/tvmode.css'
import './tv/tv.css'
import { startRegion } from './language/kept'
import { serverSpeaks, setLanguage, startingLanguage, useLanguage } from '../i18n'
import { installTVInput } from '../tv'
import { installTvMode, useTvMode } from '../tvmode/mode'
import App from './App'
// The looks, last of all (after the app's own parts and theirs), so a look's rules win over the shared ones.
import '../ultrawide.css'

// A TV remote, a game controller and the arrow keys move the focus, and Back goes back, as in every Witty app.
installTVInput()
// TV mode, if this device is in it or the address asks for it (?tv=1): before the first page, which is asked for by it.
const tvReady = installTvMode()

// After the server is updated, a page that was open asks for parts that are gone. Load the new app instead, once: a second
// failure within a minute is a real fault, and the page says so.
window.addEventListener('vite:preloadError', (e) => {
  // With no network there is no newer app to load, and a movie may be playing from this device.
  if (!navigator.onLine) return
  try {
    const last = Number(sessionStorage.getItem('wms.staleReload') || 0)
    if (Date.now() - last < 60_000) return
    sessionStorage.setItem('wms.staleReload', String(Date.now()))
  } catch { /* storage off: reload once for this event all the same */ }
  e.preventDefault()
  window.location.reload()
})

// The whole app is drawn again when the language changes, so every word follows it.
function InLanguage({ children }: { children: ReactNode }) {
  // Turning TV mode on or off draws the app again, as a new language does: every part reads the kind of device once.
  const lang = useLanguage()
  const tv = useTvMode()
  return <Fragment key={lang + (tv ? ':tv' : '')}>{children}</Fragment>
}

// This app's server says its pages in the app's language itself.
serverSpeaks()

// The words come before the first page, and in TV mode its stylesheet.
startRegion()
void Promise.all([setLanguage(startingLanguage()).catch(() => undefined), tvReady]).finally(() => {
  createRoot(document.getElementById('root')!).render(<StrictMode><InLanguage><App /></InLanguage></StrictMode>)
})

// Once the app is up and quiet: what it shows with no network.
setTimeout(() => void import('./offlinePage').then((m) => m.keepOfflinePage()).catch(() => {}), 6000)
