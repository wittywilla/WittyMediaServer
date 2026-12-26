// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The app's frame: the server's menu (renderMenu, through the app's
// wire), laid out by witty-screens' Frame and painted by the renderer's FrameView, as the Rust client draws it. The
// page sits in what the frame leaves free. The server's name keeps its own colours (GET /server's nameParts).

import { MainMenu } from '../shared/settings/mainMenu'
import { useMemo, useEffect, useState, type CSSProperties, type ReactNode } from 'react'
import { tvMenu } from '../tv/rules'
import { useLocation, useNavigate } from 'react-router-dom'
import { t } from '../../i18n'
import { fetchNavigation, keptNavigation, onChange } from '../../sdui/client'
import { act, hrefFor } from '../../sdui/frame/act'
import FrameView from '../../sdui/frame/FrameView'
import { useFrameDocument } from '../../sdui/frame/pageDocument'
import type { Stop } from '../../sdui/frame/scene'
import { useFrame } from '../../sdui/frame/useFrame'
import { UpdateScreen } from '../../sdui/render/UpdateScreen'
import { plan } from '../../sdui/routes'
import type { Action, Menu } from '../../sdui/screens'
import { toast } from '../../ui/Toast'
import '../../sdui/sdui.css'
import { LookContext } from '../../sdui/uprightCards'
import { useDevice } from '../../sdui/useDevice'
import { VersionError } from '../../sdui/version'
import { useSession } from '../session'
import { useBellBadges, withBell } from '../notify/bell'
import { withArrange } from './arrange'
import { LevelGate } from '../tv/OnAComputer'
import { useTvKeys } from '../tv/useTvKeys'
import { IconBack } from '../../icons'
import { useTvMode } from '../../tvmode/mode'
import { LoadFailed, styled } from '../ui/parts'
import { why } from '../words'
import { AppSduiHost } from './host'
import { nativeScreen, ownAddress } from './natives'
import { missingWords } from './words'

const looks = import.meta.glob(['../../looks/*.css', '!../../looks/index.css'])

export default function ServerFrame({ children }: { children: ReactNode }) {
  return <AppSduiHost><MenuFrame>{children}</MenuFrame></AppSduiHost>
}

function MenuFrame({ children }: { children: ReactNode }) {
  const device = useDevice()
  const { server, me } = useSession()
  const loc = useLocation()
  const go = useNavigate()
  const [menu, setMenu] = useState<Menu | null>(() => keptNavigation(device))
  const [failed, setFailed] = useState<unknown>(null)
  const [tries, setTries] = useState(0)
  useEffect(() => {
    let on = true
    setFailed(null)
    fetchNavigation(device).then((m) => { if (on) setMenu(m) }, (e) => { if (on) setFailed(e) })
    return () => { on = false }
  }, [device, tries])
  useEffect(() => onChange(() => setTries((n) => n + 1)), [])
  // The look's id is on <html> too, where the theme engine's finishes are (html[data-experience=…] in finish.css and a
  // look's own file never matched without it), and off again when the frame goes (signing out).
  const experience = menu?.shell?.experience || ''
  useEffect(() => {
    if (!experience) return
    const root = document.documentElement
    root.dataset.experience = experience
    // A look's own sheet comes when the look is chosen, not all fourteen on every first visit.
    looks[`../../looks/${experience}.css`]?.().catch(() => {})
    return () => { delete root.dataset.experience }
  }, [experience])
  // "letter" is the default choice, drawn as the logo; only letters the owner asked for stand in its place.
  const mark = server.mark.kind === 'initials' || server.mark.kind === 'text' ? server.mark.shown : ''
  const tv = useTvMode()
  // The browser tab wears the server's icon too: the owner's letters or picture, or else the logo.
  const picture = server.mark.kind === 'image' ? server.mark.picture : ''
  useEffect(() => {
    let link = document.querySelector<HTMLLinkElement>('link[rel="icon"]')
    if (!link) link = document.head.appendChild(Object.assign(document.createElement('link'), { rel: 'icon' }))
    link.removeAttribute('type')
    const letters = mark.replace(/[<>&]/g, '')
    link.href = letters ? 'data:image/svg+xml,' + encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><rect width="32" height="32" rx="7" fill="#2b2b33"/><text x="16" y="22" font-family="system-ui,sans-serif" font-size="${letters.length > 2 ? 12 : 16}" font-weight="700" text-anchor="middle" fill="#fff">${letters}</text></svg>`) : picture || '/icon.svg'
  }, [mark, picture])
  // The bell is the app's own entry: the server's menu has none.
  const belled = useMemo(() => menu && withBell(menu, t('Notifications')), [menu, t('Notifications')]) // eslint-disable-line react-hooks/exhaustive-deps
  // A TV's bar holds four tabs; the rest go under More.
  const shown = useMemo(() => belled && (tv ? tvMenu(belled) : withArrange(belled, t('Edit menu'))), [tv, belled, t('Edit menu')]) // eslint-disable-line react-hooks/exhaustive-deps
  const page = useFrameDocument()
  const frame = useFrame(shown, page, loc, { name: server.name, colouring: 'auto', parts: styled(server.nameParts), mark, picture: server.mark.picture })
  const { tab, back } = useTvKeys(tv, belled, frame)
  const badges = useBellBadges(frame.scene)
  if (failed instanceof VersionError) return <UpdateScreen older={failed.older} admin={me?.role === 'admin'} />
  const [top, right, bottom, left] = frame.insets
  const run = (a: Action | null) => {
    // A screen of the app's own with no address in the shared table (and remote control, which is a page here).
    const step = plan(a || undefined)
    if (step.do === 'screen' || (a?.type === 'native' && a.to === 'remote')) {
      const what = nativeScreen(a?.to ?? '', step.do === 'screen' ? step.item : undefined)
      if (what.do === 'go') go(what.to)
      else if (what.do === 'say') toast(missingWords(what.what), { tone: 'warn' })
      return
    }
    act(a, { go: (to) => go(ownAddress(to)), back: () => go(-1), open: (url) => { window.open(url, '_blank', 'noopener,noreferrer') } })
  }
  const hrefOf = (s: Stop) => hrefFor(s.action as Action | undefined)
  return (
    <div className="app app-framed" data-experience={experience || undefined} data-nav-style={menu?.shell?.nav || undefined} data-r-dock={frame.dockAt.at === 'bottom' ? undefined : frame.dockAt.at}
      style={{ '--frame-top': top + 'px', '--frame-right': right + 'px', '--frame-bottom': bottom + 'px', '--frame-left': left + 'px', '--dock-side': frame.dockAt.side + 'px' } as CSSProperties}>
      <a className="skip-link" data-nav-skip={tv ? '' : undefined} href="#main">{t('Skip to content')}</a>
      {frame.scene && <FrameView scene={frame.scene} rightToLeft={frame.rightToLeft} onPick={(i) => run(frame.pick(i) as Action | null)} hrefOf={hrefOf} badges={badges} />}
      {/* For a pointer: a remote has its own Back, and the arrows pass over this one. */}
      {tv && !tab && <button type="button" className="tv-back" data-nav-skip="" onClick={back} aria-label={t('Back')}><IconBack /></button>}
      <div className="main">
        {failed && !menu ? <LoadFailed what={t('The menu')} why={why(failed)} retry={() => setTries((x) => x + 1)} /> : null}
        {frame.failed ? <LoadFailed what={t('The menu')} why={t('This browser couldn’t lay it out.')} retry={frame.retry} /> : null}
        <main className="content" id="main" tabIndex={-1}><LookContext.Provider value={experience}><MainMenu.Provider value={menu?.items ?? (failed ? [] : undefined)}>{tv ? <LevelGate back={back}>{children}</LevelGate> : children}</MainMenu.Provider></LookContext.Provider></main>
      </div>
    </div>
  )
}
