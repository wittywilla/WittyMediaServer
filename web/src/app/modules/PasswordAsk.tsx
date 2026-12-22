// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// The password dialog for a module's route that asks for it. It is drawn by the app, outside the view's frame, and what
// is typed lives in its own state for the one request: closing it forgets it.

import { useCallback, useEffect, useRef, useState, type FormEvent, type ReactNode } from 'react'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input } from '../../ui/Field'
import { Dialog } from '../../ui/Overlay'
import { LIMITS } from '../api/client.generated'
import { CodeField, codeProblem } from '../code'
import { useSession } from '../session'
import { why } from '../words'
import { problemOf } from '../views/bridge'
import { triesAgain, type AskPassword, type Confirm } from './confirm'

type Asking = {
  words?: string
  send: (c: Confirm) => Promise<unknown>
  done: (answer: { value: unknown } | { error: unknown } | null) => void
}

/** `ask` opens the dialog (one at a time: a second asking meanwhile gets nothing); put `dialog` in what is drawn. */
export function usePasswordAsk(from: string): { ask: AskPassword; dialog: ReactNode; cancel: () => void } {
  const [asking, setAsking] = useState<Asking | null>(null)
  const open = useRef<Asking | null>(null)
  const ask = useCallback<AskPassword>(<T,>(words: string | undefined, send: (c: Confirm) => Promise<T>) =>
    new Promise<{ value: T } | null>((resolve, reject) => {
      if (open.current) { resolve(null); return }
      const next: Asking = {
        words, send,
        done: (answer) => {
          if (open.current !== next) return
          open.current = null
          setAsking(null)
          if (!answer) resolve(null)
          else if ('error' in answer) reject(answer.error)
          else resolve({ value: answer.value as T })
        },
      }
      open.current = next
      setAsking(next)
    }), [])
  const cancel = useCallback(() => open.current?.done(null), [])
  useEffect(() => cancel, [cancel])
  return { ask, cancel, dialog: asking && <PasswordAsk from={from} asking={asking} /> }
}

function PasswordAsk({ from, asking }: { from: string; asking: Asking }) {
  const { me } = useSession()
  const [password, setPassword] = useState('')
  const [code, setCode] = useState('')
  const [askCode, setAskCode] = useState(!!me?.twoFactor)
  const [failure, setFailure] = useState('')
  const [busy, setBusy] = useState(false)
  const ready = password !== '' && (!askCode || code.trim() !== '')
  const close = () => { if (!busy) asking.done(null) }
  const submit = async (e: FormEvent) => {
    e.preventDefault()
    if (busy || !ready) return
    setBusy(true)
    setFailure('')
    try {
      asking.done({ value: await asking.send({ password, ...(askCode ? { code } : {}) }) })
    } catch (error) {
      const problem = problemOf(error)
      if (!triesAgain(problem.status ?? 0, problem.code)) { asking.done({ error }); return }
      setBusy(false)
      setPassword('')
      setCode('')
      if (problem.code === 'code_needed' || problem.code === 'code_wrong') { setAskCode(true); setFailure(codeProblem(error)) }
      else setFailure(problem.title || why(error))
    }
  }
  return (
    <Dialog alert size="sm" title={t('{module} asks for your password', { module: from })} description={asking.words} onClose={close}>
      <form className="ui-dialog-form" onSubmit={submit}>
        <input type="text" hidden readOnly autoComplete="username" value={me?.name ?? ''} />
        <Field label={t('Your password')} required>
          <Input type="password" autoComplete="current-password" autoFocus maxLength={LIMITS.Confirmation.password.maxLength}
            value={password} onChange={(e) => setPassword(e.target.value)} spellCheck={false} />
        </Field>
        {askCode && <CodeField value={code} onChange={setCode} />}
        {failure && <div className="error" role="alert">{failure}</div>}
        <div className="actions app-actions">
          <Button variant="ghost" disabled={busy} onClick={close}>{t('Cancel')}</Button>
          <Button type="submit" variant="primary" busy={busy} disabled={!ready}>{t('Confirm')}</Button>
        </div>
      </form>
    </Dialog>
  )
}
