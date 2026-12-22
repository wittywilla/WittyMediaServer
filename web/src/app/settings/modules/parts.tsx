// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useId, useState, type FormEvent, type ReactNode } from 'react'
import { num, t } from '../../../i18n'
import { Button } from '../../../ui/Button'
import { Switch } from '../../../ui/Field'
import { ask, Dialog } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import {
  getModuleIconPath, installFromStore, removeModule, setModule,
  type Module, type ModuleAsk, type ModuleWarning, type StoreInstall, type StoreModule, type StoreVersion, type Task,
} from '../../api/client.generated'
import { BASE, Failed } from '../../api/http'
import { useSession } from '../../session'
import { Bar, Tick } from '../../ui/parts'
import { why } from '../../words'
import { attempt, type Modules } from './data'
import { notes, pick, risks, type Item } from './list'

/** A module's picture, or its first letter when it isn't installed or has none. */
export function ModuleIcon({ item, big }: { item: Pick<Item, 'id' | 'name' | 'here'>; big?: boolean }) {
  const [none, setNone] = useState(false)
  const look = 'mod-icon' + (big ? ' big' : '')
  if (!item.here || none) return <span className={look} aria-hidden="true">{item.name.slice(0, 1).toUpperCase()}</span>
  return <img className={look} src={`${BASE}${getModuleIconPath(item.id)}?v=${encodeURIComponent(item.here.version)}`} alt="" loading="lazy" onError={() => setNone(true)} />
}

export const megabytes = (bytes: number) => t('{n} MB', { n: num(Math.max(0.1, Math.round(bytes / 1048576 * 10) / 10)) })

export function StatePill({ m }: { m: Module }) {
  if (!m.enabled) return <span className="set-pill">{t('Off')}</span>
  switch (m.state) {
    case 'running': return <span className="set-pill live">{t('On')}</span>
    case 'starting': return <span className="set-pill">{t('Starting')}</span>
    case 'waiting': return <span className="set-pill">{t('Ready when needed')}</span>
    case 'disabled': return <span className="set-pill warn">{t('Not working')}</span>
    default: return <span className="set-pill">{t('Stopped')}</span>
  }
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
  return (
    <ul className="mod-asks">
      {asks.map((a) => {
        const words = <><b>{a.means}</b>{fresh?.includes(a.capability) && <span className="set-pill live">{t('New')}</span>}<span className="muted">{a.why}</span></>
        if (!a.optional || !choose || !chosen) return <li key={a.capability}>{words}{!a.optional && choose && <span className="muted">{t('It can’t work without this.')}</span>}</li>
        return <li key={a.capability}><Tick checked={chosen.includes(a.capability)} onChange={(on) => choose(on ? [...chosen, a.capability] : chosen.filter((c) => c !== a.capability))} title={a.means} text={a.why} /></li>
      })}
    </ul>
  )
}

/** Agrees to what a module asks for: to turn it on, to change what it may do, or to let an update run. */
export function AgreeDialog({ title, words, asks, granted, fresh, confirm, send, close }: { title: string; words: string; asks: ModuleAsk[]; granted: string[]; fresh?: string[]; confirm: string; send: (grants: string[]) => Promise<unknown>; close: () => void }) {
  const [chosen, setChosen] = useState(granted.filter((g) => asks.some((a) => a.optional && a.capability === g)))
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState('')
  const go = async () => {
    setBusy(true)
    setFailure('')
    try { await send([...asks.filter((a) => !a.optional).map((a) => a.capability), ...chosen]); close() } catch (e) { setFailure(why(e)); setBusy(false) }
  }
  return (
    <Dialog title={title} description={words} onClose={close}
      actions={<><Button variant="ghost" onClick={close}>{t('Cancel')}</Button><Button variant="primary" busy={busy} onClick={() => void go()}>{confirm}</Button></>}>
      <Asks asks={asks} chosen={chosen} choose={setChosen} fresh={fresh} />
      {failure && <div className="error" role="alert">{failure}</div>}
    </Dialog>
  )
}

/** What has to be accepted before something is installed. Each has its own tick, so none is passed over. */
export function Warnings({ warnings, accepted, accept }: { warnings: ModuleWarning[]; accepted: string[]; accept: (now: string[]) => void }) {
  return (
    <div className="mod-asks">
      {warnings.map((w) => <Tick key={w.risk} checked={accepted.includes(w.risk)} onChange={(on) => accept(on ? [...accepted, w.risk] : accepted.filter((r) => r !== w.risk))} title={w.detail} text={t('I understand, and want it anyway.')} />)}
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
    await attempt(() => send({ offer, version }, {}))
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
      <Warnings warnings={version.warnings} accepted={accepted} accept={setAccepted} />
      {version.warnings.some((w) => w.risk === 'key') && <p>{t('The key it’s signed with: {key}', { key: offer.fingerprint })}</p>}
      {failure && <div className="error" role="alert">{failure}</div>}
    </Dialog>
  )
}

/** Turns a module on or off. Turning it on asks first, when it needs something nobody agreed to yet. */
export function OnOff({ m, modules }: { m: Module; modules: Modules }) {
  const { http } = useSession()
  const [agreeing, setAgreeing] = useState(false)
  const [busy, setBusy] = useState(false)
  const set = async (enabled: boolean, grants: string[]) => { await setModule(http, m.id, { enabled, grants }); modules.reload() }
  const change = async (on: boolean) => {
    if (on && m.asks.some((a) => !a.optional && !m.grants.includes(a.capability))) { setAgreeing(true); return }
    setBusy(true)
    await attempt(() => set(on, m.grants), on ? t('{name} is on', { name: m.name }) : t('{name} is off', { name: m.name }))
    setBusy(false)
  }
  return (
    <>
      <Switch label={t('{name} is on', { name: m.name })} checked={m.enabled} disabled={busy || !!modules.working} onChange={(on) => void change(on)} />
      {agreeing && <AgreeDialog title={t('Turn on {name}?', { name: m.name })} words={t('This is what it asks for. You can change it later on its page.')} asks={m.asks} granted={m.grants}
        confirm={t('Turn on')} close={() => setAgreeing(false)} send={async (grants) => { await set(true, grants); toast(t('{name} is on', { name: m.name })) }} />}
    </>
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
