// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// The box modules run in: which parts of it this system has, and which an administrator lets modules run without. A part
// is let go only by its own tick, and only after a dialog that says what a module could then do. The password is asked
// for by the app itself, where every call goes through (api/http.ts and Confirm.tsx), and never comes here.

import { useEffect, useRef, useState } from 'react'
import { t } from '../../../i18n'
import { Button } from '../../../ui/Button'
import { Notice } from '../../../ui/Notice'
import { Dialog } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import { getModuleBox, setModuleBoxWaiver, type ModuleBox, type ModuleBoxPart } from '../../api/client.generated'
import { Failed } from '../../api/http'
import { useChanges } from '../../events'
import { useReload } from '../../forms'
import { useSession } from '../../session'
import { LoadFailed, PageHead, Row, Section, Spinner, Tick } from '../../ui/parts'
import { why } from '../../words'
import { Back } from './ModulePage'
import './modules.css'

/** What people call a part. One this app doesn't know yet goes by the server's name for it. */
const label = (name: string): string => {
  switch (name) {
    case 'files': return t('Files')
    case 'network': return t('Network access')
    case 'ports': return t('Addresses it may reach')
    case 'programs': return t('Starting programs')
    case 'others': return t('Stopping other programs')
    case 'sockets': return t('Talking to other programs')
    case 'packets': return t('Incoming network traffic')
    default: return name
  }
}

// The server's messages name a part by its own word, so that is there too.
const Name = ({ part }: { part: ModuleBoxPart }) => {
  const words = label(part.name)
  return <>{words}{words !== part.name && <> <code dir="ltr" className="muted">{part.name}</code></>}</>
}

const Without = ({ part }: { part: ModuleBoxPart }) => <>{t('Without it, a module could:')} <bdi className="mod-box-could">{part.without}</bdi></>

/** More would be let go than was agreed to: these parts have to be asked about first. */
class More extends Error {
  readonly box: ModuleBox
  readonly parts: ModuleBoxPart[]
  constructor(box: ModuleBox, parts: ModuleBoxPart[]) { super('more'); this.box = box; this.parts = parts }
}

// Off or busy, a button here keeps the focus: `disabled` would drop it to the page's body, and then the dialogs have
// nowhere to give it back to. Pressing takes the focus itself, as Safari doesn't give it to a button that is clicked.
function Press({ off, busy, primary, press, children }: { off: boolean; busy: boolean; primary?: boolean; press: () => void; children: string }) {
  return (
    <Button variant={primary ? 'primary' : undefined} aria-disabled={off || undefined} style={off ? { opacity: .45, cursor: 'default' } : undefined}
      icon={busy && <span className="ui-btn-spin" aria-hidden="true" />} onClick={(e) => { e.currentTarget.focus(); if (!off) press() }}>{children}</Button>
  )
}

export function ModuleProtection() {
  const { http } = useSession()
  const box = useReload(() => getModuleBox(http))
  useChanges(['module', 'server'], box.reload)
  // Only what was changed here. Everything else is as the server says, also when that changes meanwhile.
  const [changes, setChanges] = useState<Record<string, boolean>>({})
  const [asking, setAsking] = useState<ModuleBoxPart[] | null>(null)
  const [busy, setBusy] = useState<'' | 'save' | 'back'>('')
  const [failure, setFailure] = useState('')
  const failed = useRef<HTMLDivElement>(null)
  // After this turn, as a dialog that has just closed gives the focus back first.
  useEffect(() => {
    if (!failure) return
    const timer = window.setTimeout(() => failed.current?.focus())
    return () => window.clearTimeout(timer)
  }, [failure])
  const ticked = (p: ModuleBoxPart) => (p.there ? p.waived : changes[p.name] ?? p.waived)

  const send = async (what: 'save' | 'back', run: () => Promise<ModuleBox | undefined>) => {
    if (busy) return
    setBusy(what)
    setFailure('')
    try {
      const now = await run()
      if (now) { box.set(now); setChanges({}); toast(t('Saved')) }
    } catch (e) { setFailure(why(e)); box.reload() }
    setBusy('')
  }
  // `agreed` are the parts the dialog listed. The box is read again before anything is sent, and once more after the
  // password was asked for, however long that took, so that nothing is let go that the dialog didn't list, such as a
  // part another administrator took back in the meantime.
  const save = (agreed: string[]) => send('save', async () => {
    const fresh = async () => {
      const now = await getModuleBox(http)
      const list = now.parts.filter(ticked), more = list.filter((p) => !p.waived)
      if (more.some((p) => !agreed.includes(p.name))) throw new More(now, more)
      return { state: now.state, without: list.map((p) => p.name) }
    }
    try {
      // `changed`: somebody else was quicker between that reading and this saving, and nothing was let go. Read once
      // more: it goes through when no more is let go than was agreed to, and is asked about again when it would be.
      try { return await setModuleBoxWaiver(http, await fresh(), { renew: fresh }) } catch (e) {
        if (!(e instanceof Failed) || e.code !== 'changed') throw e
        return await setModuleBoxWaiver(http, await fresh(), { renew: fresh })
      }
    } catch (e) {
      if (!(e instanceof More)) throw e
      box.set(e.box)
      setAsking(e.parts)
      return undefined
    }
  })
  const takeBack = () => send('back', () => setModuleBoxWaiver(http, { without: [] }))

  const value = box.value
  return (
    <>
      <Back />
      <PageHead title={t('Module protection')} desc={t('A module is a program. It runs in a box that limits what it can do on this computer. When this system lacks a part of that box, modules start only if you let them run without it.')} />
      {!value ? (box.failed ? <LoadFailed what={t('Module protection')} why={why(box.failed)} retry={box.reload} /> : <Spinner />) : (
        <>
          <div className="mod-box-state">
            <State box={value} />
            {!value.any && <Notice tone="warn" title={t('This system has no box to keep modules in.')}>{t('Only modules made by this project itself can run here, and only while you let them run without every missing part.')}</Notice>}
          </div>
          <Section title={t('Parts of the box')} actions={<Press busy={busy === 'back'} off={!!busy || !value.parts.some((p) => p.waived)} press={() => void takeBack()}>{t('Take all back')}</Press>}>
            {value.parts.map((p) => p.there ? (
              <Row key={p.name} label={<><Name part={p} /> <span className="set-pill">{t('This system has it')}</span></>}
                desc={p.waived && t('Should it ever go missing, modules may run without it. “Take all back” ends that.')} />
            ) : (
              <Row key={p.name} stack label={<><Name part={p} /> <span className="set-pill warn">{t('Missing')}</span></>} desc={<Without part={p} />}>
                <Tick checked={ticked(p)} onChange={(on) => { if (!busy) setChanges((was) => ({ ...was, [p.name]: on })) }} title={<>{t('Let modules run without this')} <span className="sr-only">{label(p.name)}</span></>} />
              </Row>
            ))}
          </Section>
          {failure && <div className="mod-box-state" ref={failed} tabIndex={-1}><Notice tone="danger" title={t('That wasn’t saved')}>{failure}</Notice></div>}
          {value.parts.some((p) => !p.there) && (
            <div className="actions app-actions">
              <Press primary busy={busy === 'save'} off={!!busy || !value.parts.some((p) => ticked(p) !== p.waived)} press={() => void save([])}>{t('Save')}</Press>
            </div>
          )}
        </>
      )}
      {asking && <LetGo parts={asking} close={() => setAsking(null)} agree={() => { setAsking(null); void save(asking.map((p) => p.name)) }} />}
    </>
  )
}

function State({ box }: { box: ModuleBox }) {
  if (!box.starts) return <Notice tone="warn" title={t('Modules don’t start here.')}>{!box.parts.some((p) => !p.there && p.waived) && t('This system lacks parts of the box, and nobody has let modules run without them.')}</Notice>
  if (box.parts.some((p) => !p.there)) return <Notice tone="warn" title={t('Modules start here, but without some of their protection.')} />
  return <Notice tone="ok" title={t('Modules start here, with all of their protection.')} />
}

/** Says what is let go, part by part, before it is. Cancel comes first and has the focus. */
function LetGo({ parts, agree, close }: { parts: ModuleBoxPart[]; agree: () => void; close: () => void }) {
  return (
    <Dialog alert title={t('Let modules run with less protection?')} onClose={close}
      description={t('This is for every module on this server, until you take it back.')}
      actions={<>
        <Button variant="ghost" autoFocus onClick={close}>{t('Cancel')}</Button>
        <Button variant="danger" onClick={agree}>{t('Let them run without')}</Button>
      </>}>
      <ul className="mod-asks">
        {parts.map((p) => <li key={p.name}><b><Name part={p} /></b><span><Without part={p} /></span></li>)}
      </ul>
    </Dialog>
  )
}
