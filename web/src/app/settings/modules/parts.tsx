// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { fileSizeText } from '../../../sizeText'
import { useEffect, useId, useState, type FormEvent, type ReactNode } from 'react'
import { t } from '../../../i18n'
import { Button } from '../../../ui/Button'
import { ask, Dialog } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import {
  getModuleIconPath, installFromStore, removeModule,
  type Module, type ModuleAsk, type ModuleWarning, type StoreInstall, type StoreModule, type StoreVersion, type Task,
} from '../../api/client.generated'
import { BASE, Failed } from '../../api/http'
import { useSession } from '../../session'
import { Bar, Tick } from '../../ui/parts'
import { why } from '../../words'
import { attempt, type Modules } from './data'
import { notes, pick, risks } from './list'

/** A module's picture, or a letter when it isn't installed or has none: the first after the name so many of them begin with. */
export function ModuleIcon({ item, big }: { item: { id: string; name: string; here?: { version: string } }; big?: boolean }) {
  const [none, setNone] = useState(false)
  const look = 'mod-icon' + (big ? ' big' : '')
  if (!item.here || none) return <span className={look} aria-hidden="true">{(item.name.replace(/^Witty(?=.)/, '') || item.name).slice(0, 1).toUpperCase()}</span>
  return <img className={look} src={`${BASE}${getModuleIconPath(item.id)}?v=${encodeURIComponent(item.here.version)}`} alt="" loading="lazy" onError={() => setNone(true)} />
}

export const megabytes = (bytes: number) => fileSizeText(bytes)

/** Stopped only for want of anything to do: it starts again by itself, so there is nothing to tell. */
export const asleep = (m: Module): boolean => m.state === 'stopped' && m.why === 'idle'

/** A badge only for what a person should know. An enabled module that runs, or rests until it is needed, has none:
 * its switch already says that it is on. */
export function StatePill({ m }: { m: Module }) {
  if (!m.enabled) return <span className="set-pill">{t('Off')}</span>
  if (m.state === 'starting') return <span className="set-pill">{t('Starting')}</span>
  if (m.state === 'disabled' || (m.state === 'stopped' && m.why && !asleep(m))) return <span className="set-pill warn">{t('Has a problem')}</span>
  return null
}

/** Something to know about a module, or to do about it. */
export function Note({ title, children, action, tone }: { title: string; children?: ReactNode; action?: ReactNode; tone?: 'warn' | 'danger' }) {
  return (
    <div className={'mod-note' + (tone ? ' ' + tone : '')} role={tone === 'danger' ? 'alert' : undefined}>
      <div><b>{title}</b>{children && <div>{children}</div>}</div>
      {action && <div className="mod-note-act">{action}</div>}
    </div>
  )
}

/** What is being installed or updated right now. */
export function Working({ task }: { task?: Task }) {
  return (
    <div role="status">
      {task && (
        <div className="mod-note">
          <div className="mod-working"><b>{task.title}</b>{task.detail && <span>{task.detail}</span>}<Bar value={task.percent} label={task.title} /></div>
        </div>
      )}
    </div>
  )
}

export function Notes({ text }: { text?: string }) {
  const lines = notes(text)
  if (!lines.length) return <p className="muted">{t('Its makers wrote nothing about this version.')}</p>
  return <div className="mod-notes">{lines.map((l, i) => l.kind === 'head' ? <h3 key={i}>{l.text}</h3> : <p key={i} className={l.kind === 'item' ? 'point' : undefined}>{l.text}</p>)}</div>
}

/** Everything a module asks for, in plain words. What it can do without may be left out. */
export function Asks({ asks, chosen, choose, fresh }: { asks: ModuleAsk[]; chosen?: string[]; choose?: (now: string[]) => void; fresh?: string[] }) {
  if (!asks.length) return <p className="muted">{t('It asks for nothing.')}</p>
  // An update shows what is new first; what was agreed to before is folded away. A first install is one list.
  const added = asks.filter((a) => fresh?.includes(a.capability))
  const before = asks.filter((a) => !fresh?.includes(a.capability))
  const list = (some: ModuleAsk[]) => (
    <ul className="mod-asks">
      {some.map((a) => {
        const words = <><b>{a.means}</b>{fresh?.includes(a.capability) && <span className="set-pill live">{t('New')}</span>}<span className="muted">{a.why}</span></>
        if (!a.optional || !choose || !chosen) return <li key={a.capability}>{words}{!a.optional && choose && <span className="muted">{t('It can’t work without this.')}</span>}</li>
        return <li key={a.capability}><Tick checked={chosen.includes(a.capability)} onChange={(on) => choose(on ? [...chosen, a.capability] : chosen.filter((c) => c !== a.capability))} title={a.means} text={a.why} /></li>
      })}
    </ul>
  )
  if (!added.length || !before.length) return list(asks)
  return (
    <>
      <h3>{t('New in this version')}</h3>
      {list(added)}
      <details><summary>{t('You agreed to these before')}</summary>{list(before)}</details>
    </>
  )
}

/** Agrees to what a module asks for: to turn it on, to change what it may do, or to let an update run. */
type Agree = { title: string; version: string; asks: ModuleAsk[]; granted: string[]; fresh?: string[] }

/**
 * Asks to agree to what a module may do. It keeps what it showed when it opened, whatever changes behind it, and sends
 * the version that belongs to that. When the server says it is another by now (409 `changed`), nothing was agreed: the
 * dialog shows what is asked for now, says so, and needs another press.
 */
export function AgreeDialog({ title, version, asks, granted, fresh, words, confirm, send, reload, close }: Agree & { words: string; confirm: string; send: (grants: string[], version: string) => Promise<void>; reload: () => void; close: () => void }) {
  const [shown, setShown] = useState<Agree>({ title, version, asks, granted, fresh })
  const [chosen, setChosen] = useState(granted.filter((g) => asks.some((a) => a.optional && a.capability === g)))
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState('')
  const [stale, setStale] = useState(false)
  // The list was replaced under the person's eyes: said until they press again.
  const [moved, setMoved] = useState(false)
  // The new version's list has arrived. What was chosen stays chosen where it is still asked for; nothing is added.
  if (stale && version !== shown.version) {
    setShown({ title, version, asks, granted, fresh })
    setChosen(chosen.filter((c) => asks.some((a) => a.optional && a.capability === c)))
    setStale(false)
    setBusy(false)
    setMoved(true)
  }
  // It never came: a press then asks the server again, which refuses what is out of date.
  useEffect(() => {
    if (!stale) return
    const timer = window.setTimeout(() => setBusy(false), 5000)
    return () => window.clearTimeout(timer)
  }, [stale])
  const go = async () => {
    setBusy(true)
    setFailure('')
    setMoved(false)
    try { await send([...shown.asks.filter((a) => !a.optional).map((a) => a.capability), ...chosen], shown.version); close() } catch (e) {
      setFailure(why(e))
      if (e instanceof Failed && e.code === 'changed') { setStale(true); reload() } else setBusy(false)
    }
  }
  return (
    <Dialog title={shown.title} description={words} onClose={close}
      actions={<><Button variant="ghost" onClick={close}>{t('Cancel')}</Button><Button variant="primary" aria-disabled={busy || undefined} aria-busy={busy || undefined} icon={busy && <span className="ui-btn-spin" aria-hidden="true" />} onClick={(e) => { e.currentTarget.focus(); if (!busy) void go() }}>{confirm}</Button></>}>
      {failure && <div className="error" role="alert">{failure}{moved && <> {t('This is what it asks for now. Press again if you agree.')}</>}</div>}
      <Asks asks={shown.asks} chosen={chosen} choose={setChosen} fresh={shown.fresh} />
    </Dialog>
  )
}

/** A warning's words in full. The key's fingerprint in them stands apart, to compare by eye; about a publisher it is always there. */
function WarningWords({ warning: { risk, detail }, fingerprint }: { warning: ModuleWarning; fingerprint: string }) {
  const key = fingerprint && <code dir="ltr" className="mod-fingerprint">{fingerprint}</code>
  const at = fingerprint ? detail.indexOf(fingerprint) : -1
  if (at < 0) return <>{detail}{risk === 'publisher' && key && <> {key}</>}</>
  return <>{detail.slice(0, at)}{key}{detail.slice(at + fingerprint.length)}</>
}

/** What has to be accepted before something is installed. Each has its own tick, so none is passed over. */
/** A risk someone accepted for a module, said in the past: what they accepted it in spite of. */
export function riskWords(risk: string): string {
  switch (risk) {
    case 'unfinished': return t('Its makers said it isn’t finished.')
    case 'broken': return t('Its makers took this version back.')
    case 'failed': return t('This version kept failing on this server.')
    case 'older': return t('It is older than a version this server had.')
    case 'server': return t('It was made for another version of the server.')
    case 'key': return t('It is signed by someone else than before, and gets the data kept here.')
    case 'publisher': return t('This server didn’t know its publisher yet.')
    default: return risk
  }
}

export function Warnings({ warnings, fingerprint, accepted, accept }: { warnings: ModuleWarning[]; fingerprint: string; accepted: string[]; accept: (now: string[]) => void }) {
  return (
    <div className="mod-asks">
      {warnings.map((w) => <Tick key={w.risk} checked={accepted.includes(w.risk)} onChange={(on) => accept(on ? [...accepted, w.risk] : accepted.filter((r) => r !== w.risk))} title={<WarningWords warning={w} fingerprint={fingerprint} />} text={t('I understand, and want it anyway.')} />)}
    </div>
  )
}

type Choice = { offer: StoreModule; version: StoreVersion }

/** Installs from a store: asks about what has to be accepted, and about other modules it needs. */
export function useInstall(modules: Modules) {
  const { http } = useSession()
  const [asking, setAsking] = useState<Choice | null>(null)
  const [busy, setBusy] = useState('')
  const send = async (c: Choice, body: Omit<StoreInstall, 'store' | 'version'>): Promise<void> => {
    const whole = { ...body, store: c.offer.store, version: c.version.version }
    try { modules.follow(await installFromStore(http, c.offer.id, whole)) } catch (e) {
      if (!(e instanceof Failed) || e.code !== 'needs_modules' || body.withNeeded) throw e
      if (await ask({ title: t('{name} needs other modules', { name: c.offer.name }), body: why(e), confirm: t('Install them too') })) await send(c, { ...body, withNeeded: true })
    }
  }
  /** The channel a module goes by: its own, else the server's. */
  const channelOf = (id: string | undefined) => modules.channels?.modules.find((m) => m.id === id)?.follows ?? modules.channels?.default
  const install = async (offer: StoreModule | undefined, version: StoreVersion | undefined = pick(offer, channelOf(offer?.id))) => {
    if (!offer || !version) return
    if (version.warnings.length) { setAsking({ offer, version }); return }
    setBusy(offer.id)
    // What has to be accepted may have changed since the list was read.
    if (!await attempt(() => send({ offer, version }, {}))) modules.reload()
    setBusy('')
  }
  const dialog = asking && <RiskDialog choice={asking} send={(accept) => send(asking, { accept })} close={() => setAsking(null)} />
  return { install, busy, dialog, channelOf }
}

function RiskDialog({ choice: { offer, version }, send, close }: { choice: Choice; send: (accept: string[]) => Promise<void>; close: () => void }) {
  const all = risks(version.warnings)
  const [accepted, setAccepted] = useState<string[]>([])
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState('')
  const go = async () => {
    setBusy(true)
    setFailure('')
    try { await send(all); close() } catch (e) { setFailure(why(e)); setBusy(false) }
  }
  return (
    <Dialog alert title={t('Install {name} {version}?', { name: offer.name, version: version.version })} onClose={close}
      description={t('There’s something to know first.')}
      actions={<><Button variant="ghost" onClick={close}>{t('Cancel')}</Button><Button variant="danger" busy={busy} disabled={all.some((r) => !accepted.includes(r))} onClick={() => void go()}>{t('Install anyway')}</Button></>}>
      <Warnings warnings={version.warnings} fingerprint={offer.fingerprint} accepted={accepted} accept={setAccepted} />
      {version.warnings.some((w) => w.risk === 'key') && <p>{t('The key it’s signed with: {key}', { key: offer.fingerprint })}</p>}
      {failure && <div className="error" role="alert">{failure}</div>}
    </Dialog>
  )
}

/** Removes a module, and asks whether what it kept goes too. */
export function RemoveDialog({ m, close, done }: { m: Module; close: () => void; done: () => void }) {
  const { http } = useSession()
  const [keep, setKeep] = useState(true)
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState('')
  const form = useId()
  const go = async (e: FormEvent) => {
    e.preventDefault()
    setBusy(true)
    setFailure('')
    try { await removeModule(http, m.id, { keepData: keep }); toast(t('{name} removed', { name: m.name })); close(); done() } catch (x) { setFailure(why(x)); setBusy(false) }
  }
  return (
    <Dialog title={t('Remove {name}?', { name: m.name })} description={t('The module’s program and everything it adds to the server are deleted. Your own media files stay where they are.')} onClose={close}
      actions={<><Button variant="ghost" onClick={close}>{t('Cancel')}</Button><Button type="submit" form={form} variant="danger" busy={busy}>{t('Remove')}</Button></>}>
      <form id={form} onSubmit={(e) => void go(e)}>
        <Tick checked={keep} onChange={setKeep} title={t('Keep its data')} text={t('Its settings and what it saved are there again if you install it later.')} />
        {!keep && <p role="status">{t('Deleted for good: the module’s settings, its database and files on this server, and what each person saved in it.')}</p>}
        {failure && <div className="error" role="alert">{failure}</div>}
      </form>
    </Dialog>
  )
}
