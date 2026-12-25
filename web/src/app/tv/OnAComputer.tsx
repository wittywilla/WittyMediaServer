// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What TV mode shows in place of a screen a remote doesn't suit. A television has nowhere else to go, so its card has
// the page's address, in words and as a QR code a phone can open. A computer in TV mode can simply leave it, at the
// same page. Both say what is set now, as far as this person may see it.

import { createContext, Fragment, useContext, useEffect, useRef, useState, type ReactNode } from 'react'
import { useLocation } from 'react-router-dom'
import { QrCode } from '../../components/QrCode'
import { bidi, t, tx } from '../../i18n'
import { IconDevices } from '../../icons'
import { TV_LEVELS } from '../../sdui/tvLevels'
import { leaveTvMode, tvClient, useTvMode } from '../../tvmode/mode'
import { Button } from '../../ui/Button'
import { Dialog } from '../../ui/Overlay'
import { getTvSummary, type TvSummary } from '../api/client.generated'
import { useSession } from '../session'
import { Brand, BrandMark } from '../ui/parts'
import { addressFor, partLevel, partOf, screenFor } from './rules'
import { serverOrigin } from '../api/http.ts'
import { menuWords } from '../words'
import './words'
import { linked } from '../../ui/linked'

const NOTHING = { lines: [], addresses: [] }
// With no summary to ask for (a part of a page, or a screen that has none) nothing is asked: the server answers 404 for
// anything that isn't a screen's summary, and the address is then the one this page was opened at.
function useSummary(id?: string): Pick<TvSummary, 'lines' | 'addresses'> {
  const { http } = useSession()
  const [said, setSaid] = useState<Pick<TvSummary, 'lines' | 'addresses'>>(NOTHING)
  useEffect(() => {
    if (!id || id === 'none') { setSaid(NOTHING); return }
    let live = true
    // Without it the card still says where to go.
    getTvSummary(http, id).then((s) => { if (live) setSaid(s) }, () => undefined)
    return () => { live = false }
  }, [http, id])
  return said
}

// An address in words breaks only after a "/", never inside a name.
const Address = ({ text }: { text: string }) => (
  <bdi className="tvl-address" dir="ltr">{text.split('/').map((part, i) => <Fragment key={i}>{i > 0 && <>/<wbr /></>}{part}</Fragment>)}</bdi>
)

const SetNow = ({ lines }: { lines: string[] }) => (lines.length ? <p className="tvl-now"><b>{t('Set now')}</b> {lines.map(bidi).join(' · ')}</p> : null)

const onTelevision = () => tvClient() === 'tvDevice'
const note = () => tx(onTelevision() ? TV_LEVELS.note : TV_LEVELS.noteDesktop)

// Whether what is drawn is only to be looked at.
const ShownOnly = createContext(false)

/** A page's content with every control off, each section a stop for the remote so a long page can be read to its end. */
function Looking({ children }: { children: ReactNode }) {
  const box = useRef<HTMLFieldSetElement>(null)
  useEffect(() => {
    const el = box.current
    if (!el) return
    const mark = () => el.querySelectorAll<HTMLElement>('section:not([tabindex])').forEach((s) => { s.tabIndex = 0 })
    mark()
    const watch = new MutationObserver(mark)
    watch.observe(el, { childList: true, subtree: true })
    return () => watch.disconnect()
  }, [])
  return <ShownOnly.Provider value><fieldset ref={box} className="tvl-looking" disabled aria-label={t('Shown only')}>{children}</fieldset></ShownOnly.Provider>
}

/** The page as much as TV mode offers of it: whole, shown only, or a card that says where to change it. */
export function LevelGate({ children, back }: { children: ReactNode; back: () => void }) {
  const { pathname, search } = useLocation()
  const screen = screenFor(pathname)
  if (!screen || screen.level === 'full') return <>{children}</>
  return <Instead key={screen.id} title={menuWords(screen.title)} path={pathname + search} summary={screen.summary} back={back}>{screen.level === 'view' ? children : undefined}</Instead>
}

function Instead({ title, path, summary, back, children }: { title: string; path: string; summary?: string; back: () => void; children?: ReactNode }) {
  const { server } = useSession()
  const { lines, addresses } = useSummary(summary)
  const television = onTelevision()
  const address = addressFor(serverOrigin(), path, addresses)
  const first = useRef<HTMLDivElement>(null)
  useEffect(() => { first.current?.querySelector('button')?.focus({ preventScroll: true }) }, [])
  const code = <QrCode text={address} label={t('QR code that opens {title} on a phone or computer', { title })} />
  const buttons = (
    <div className="tvl-actions" data-nav-group ref={first}>
      {!television && <Button variant="primary" data-tv-first onClick={leaveTvMode}>{t('Leave TV mode')}</Button>}
      <Button variant={television ? 'primary' : undefined} data-tv-first={television || undefined} onClick={back}>{t('Back')}</Button>
    </div>
  )
  if (children) {
    return (
      <div className="tvl-shown">
        <section className="tvl-banner" aria-labelledby="tvl-title">
          <IconDevices />
          <div><h1 id="tvl-title">{t('{title}: shown only', { title })}</h1><p>{note()} {television && <Address text={address} />}</p></div>
          {television && code}
          {buttons}
        </section>
        <Looking>{children}</Looking>
      </div>
    )
  }
  return (
    <section className="tvl-card" aria-labelledby="tvl-title">
      <p className="tvl-brand"><BrandMark server={server} /><Brand server={server} /></p>
      <h1 id="tvl-title"><IconDevices /> {title}</h1>
      <p className="tvl-note">{television ? t('Change this from a computer or phone.') : note()}</p>
      {television && <figure>{code}<figcaption>{linked(t('or open {address}'), { address: <Address text={address} /> })}</figcaption></figure>}
      <SetNow lines={lines} />
      {buttons}
      {television && <p className="tvl-foot">{note()} {t('What you change there applies on this TV too.')}</p>}
    </section>
  )
}

/** A part of a page that is otherwise whole in TV mode (the table's `parts`): itself, itself with its controls off, or a
 * note in its place. Outside TV mode it is always itself. */
export function TvPart({ id, children }: { id: string; children: ReactNode }) {
  const level = useTvMode() ? partLevel(id) : 'full'
  if (level === 'full') return <>{children}</>
  if (level === 'view') return <Looking>{children}</Looking>
  return <PartNote title={tx(partOf(id)?.title)} />
}

function PartNote({ title }: { title: string }) {
  const { addresses } = useSummary()
  const { pathname } = useLocation()
  const television = onTelevision()
  return (
    <div className="tvl-part" role="note">
      <IconDevices />
      <p><b>{title}</b> {note()} {television && <Address text={addressFor(serverOrigin(), pathname, addresses)} />}</p>
      {!television && <Button size="sm" onClick={leaveTvMode}>{t('Leave TV mode')}</Button>}
    </div>
  )
}

/** For a button that opens an editor: `instead` is what to show in place of it in TV mode, null when it may open. */
export function useTvPart(id: string): ((close: () => void) => ReactNode) | null {
  const tv = useTvMode()
  const shown = useContext(ShownOnly)
  if (shown || !tv || partLevel(id) !== 'desktopOnly') return null
  return (close) => <PartDialog title={tx(partOf(id)?.title)} close={close} />
}

function PartDialog({ title, close }: { title: string; close: () => void }) {
  const { addresses } = useSummary()
  const { pathname, search } = useLocation()
  const television = onTelevision()
  const address = addressFor(serverOrigin(), pathname + search, addresses)
  return (
    <Dialog title={title} onClose={close} size="sm" actions={television
      ? <Button variant="primary" onClick={close}>{t('OK')}</Button>
      : <><Button onClick={close}>{t('Not now')}</Button><Button variant="primary" onClick={() => { close(); leaveTvMode() }}>{t('Leave TV mode')}</Button></>}>
      <div className="tvl-dialog">
        <div><p>{note()}</p>{television && <><p><Address text={address} /></p><p>{t('What you change there applies on this TV too.')}</p></>}</div>
        {television && <QrCode text={address} label={t('QR code that opens {title} on a phone or computer', { title })} />}
      </div>
    </Dialog>
  )
}
