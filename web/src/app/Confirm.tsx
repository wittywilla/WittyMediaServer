// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useRef, useState, type FormEvent } from 'react'
import { t } from '../i18n'
import { Button } from '../ui/Button'
import { Field, Input } from '../ui/Field'
import { Dialog } from '../ui/Overlay'
import { confirmMe, LIMITS } from './api/client.generated'
import { Failed } from './api/http'
import { CodeField, codeAsked, codeProblem } from './code'
import { focusInvalid } from './forms'
import { useSession } from './session'
import { why } from './words'

let open: ((resolve: (yes: boolean) => void) => void) | null = null

/** Asks for the password again, before something that can't be undone. True once the server has it. */
export function askForPassword(): Promise<boolean> {
  return new Promise((resolve) => {
    if (open) open(resolve)
    else resolve(false)
  })
}

/** Mounted once, inside the session: the dialog askForPassword opens. */
export function ConfirmHost() {
  const [resolve, setResolve] = useState<((yes: boolean) => void) | null>(null)
  useEffect(() => {
    open = (r) => setResolve((was: ((yes: boolean) => void) | null) => { was?.(false); return r })
    return () => { open = null }
  }, [])
  if (!resolve) return null
  const answer = (yes: boolean) => { resolve(yes); setResolve(null) }
  return <ConfirmDialog answer={answer} />
}

function ConfirmDialog({ answer }: { answer: (yes: boolean) => void }) {
  const { http, me } = useSession()
  const [password, setPassword] = useState('')
  const [code, setCode] = useState('')
  const [askCode, setAskCode] = useState(!!me?.twoFactor)
  const [problems, setProblems] = useState<{ password?: string; code?: string }>({})
  const [failure, setFailure] = useState('')
  const [busy, setBusy] = useState(false)
  const form = useRef<HTMLFormElement>(null)
  const submit = async (e: FormEvent) => {
    e.preventDefault()
    if (busy) return
    const found: { password?: string; code?: string } = {}
    if (!password) found.password = t('Type your password.')
    if (askCode && !code.trim()) found.code = t('Type the code from your authenticator app.')
    setProblems(found)
    setFailure('')
    if (found.password || found.code) { focusInvalid(form.current); return }
    setBusy(true)
    try {
      await confirmMe(http, { password, code: askCode ? code : undefined })
      setPassword('')
      setCode('')
      answer(true)
    } catch (err) {
      setBusy(false)
      if (err instanceof Failed && err.code === 'wrong_password') setProblems({ password: t('That isn’t your password. Try again.') })
      else if (codeAsked(err)) { setAskCode(true); setProblems({ code: codeProblem(err) }) }
      else setFailure(why(err))
      setTimeout(() => focusInvalid(form.current))
    }
  }
  return (
    <Dialog title={t('Confirm it’s you')} size="sm" onClose={() => answer(false)} description={t('Only you should be able to do this, so it takes your password again. You won’t be asked again for ten minutes on this device.')}>
      <form ref={form} className="ui-dialog-form" noValidate onSubmit={submit}>
        <input type="text" hidden readOnly autoComplete="username" value={me?.name ?? ''} />
        <Field label={t('Your password')} required error={problems.password}>
          <Input type="password" value={password} onChange={(e) => setPassword(e.target.value)} maxLength={LIMITS.Confirmation.password.maxLength} autoComplete="current-password" autoFocus />
        </Field>
        {askCode && <CodeField value={code} onChange={setCode} error={problems.code} />}
        {failure && <div className="error" role="alert">{failure}</div>}
        <div className="actions app-actions">
          <Button variant="ghost" onClick={() => answer(false)}>{t('Cancel')}</Button>
          <Button type="submit" variant="primary" busy={busy}>{t('Confirm')}</Button>
        </div>
      </form>
    </Dialog>
  )
}
