// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What picking a module's entry does: its view or page is opened, or its command is run, asking first where the entry
// has a question, and for the password when the server says the command needs it.

import { useRef, useState, type ReactNode } from 'react'
import { useNavigate } from 'react-router-dom'
import { t } from '../../i18n'
import { act as actOn } from '../../sdui/frame/act'
import { plan } from '../../sdui/routes'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { runCommand, type ModuleEntryRun } from '../api/client.generated'
import { Failed } from '../api/http'
import { confirmed, CONFIRM_NEEDED, type Confirm } from '../modules/confirm'
import { usePasswordAsk } from '../modules/PasswordAsk'
import { readReply, stepsOf } from '../screens/commands'
import { ownAddress } from '../screens/natives'
import { useSession } from '../session'
import { why } from '../words'
import { placeOf } from '../shared/settings/inside'

export type Entry = { module: string; label: string; run: ModuleEntryRun; confirm?: string; menu?: string }
/** What a title's or library's action is about. */
export type About = { item?: string; library?: string }

const TONE = { info: undefined, success: 'ok', warning: 'warn', error: 'danger' } as const

/** `run` carries an entry out; put `dialog` in what is drawn. */
export function useModuleRun(from: string): { run: (entry: Entry, about?: About) => Promise<void>; busy: boolean; dialog: ReactNode } {
  const { http } = useSession()
  const navigate = useNavigate()
  const password = usePasswordAsk(from)
  const running = useRef(false)
  const [busy, setBusy] = useState(false)

  const run = async (entry: Entry, about: About = {}) => {
    if (running.current) return
    if (entry.confirm && !await ask({ title: entry.confirm, confirm: t('Continue') })) return
    const to = placeOf({ ...entry, menu: entry.menu ?? '' })
    if (to) {
      const query = new URLSearchParams(Object.entries(about).filter((x): x is [string, string] => !!x[1])).toString()
      void navigate(query ? `${to}?${query}` : to)
      return
    }
    const op = entry.run.command
    if (!op) return
    running.current = true
    setBusy(true)
    const send = async (confirm?: Confirm) => {
      const params = { ...(about.library ? { library: about.library } : {}), ...(confirm ? { confirm } : {}) }
      const r = await runCommand(http, op, { screen: 'home', ...(about.item ? { item: about.item } : {}), ...(Object.keys(params).length ? { params } : {}) })
      return readReply(r.status, await r.json().catch(() => ({})))
    }
    const stopped = new Error('not confirmed')
    try {
      const reply = await confirmed(undefined, send, password.ask, (e) => e instanceof Failed && e.code === CONFIRM_NEEDED, () => stopped)
      if (reply.kind === 'newer') toast(t('This needs a newer server.'), { tone: 'warn' })
      else if (reply.kind === 'failed') toast(reply.failure.detail || reply.failure.title, { tone: 'danger' })
      else for (const step of stepsOf(reply.answer)) {
        if (step.do === 'message') toast(step.text, { tone: TONE[step.tone] })
        else if (step.do === 'errors') toast(Object.values(step.errors).join(' '), { tone: 'danger' })
        else if (step.do === 'go') {
          const next = plan(step.action)
          if ((next.do === 'go' || next.do === 'layer') && ownAddress(next.to) !== next.to) void navigate(ownAddress(next.to))
          else actOn(step.action, { go: (to) => void navigate(to), back: () => void navigate(-1), open: (url) => window.open(url, '_blank', 'noopener,noreferrer') })
        }
      }
    } catch (e) {
      if (e !== stopped) toast(why(e), { tone: 'danger' })
    } finally { running.current = false; setBusy(false) }
  }
  return { run, busy, dialog: password.dialog }
}
