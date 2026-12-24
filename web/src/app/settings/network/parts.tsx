// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Addresses, links and codes people copy, and the dialog that takes an administrator's password where a route wants it
// in its own request.
import { useRef, useState, type FormEvent, type ReactNode } from 'react'
import { t } from '../../../i18n'
import { Button } from '../../../ui/Button'
import { Field, Input } from '../../../ui/Field'
import { Dialog } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import { LIMITS } from '../../api/client.generated'
import { Failed } from '../../api/http'
import { CodeField, codeAsked, codeProblem } from '../../code'
import { focusInvalid } from '../../forms'
import { CopyByHand } from '../../screens/CopyByHand'
import { copyText } from '../../screens/files'
import { useSession } from '../../session'
import { why } from '../../words'
import './network.css'

export function CopyLine({ value, block, copyWord = t('Copy the code') }: { value: string; block?: boolean; copyWord?: string }) {
  const [byHand, setByHand] = useState(false)
  const copy = async () => { if (await copyText(value)) toast(t('Copied')); else setByHand(true) }
  return (
    <span className={block ? 'net-copy block' : 'net-copy'}>
      <code dir="ltr">{value}</code>
      <Button size={block ? undefined : 'sm'} onClick={() => void copy()} aria-label={block ? copyWord : t('Copy {value}', { value })}>{block ? copyWord : t('Copy')}</Button>
      {byHand && <CopyByHand text={value} onClose={() => setByHand(false)} />}
    </span>
  )
}

/** Saves base64 as a file on this computer. */
export function saveBytes(base64: string, fileName: string) {
  const url = URL.createObjectURL(new Blob([Uint8Array.from(atob(base64), (c) => c.charCodeAt(0))], { type: 'application/vnd.wittyrelay' }))
  const a = document.createElement('a')
  a.href = url
  a.download = fileName
  a.click()
  window.setTimeout(() => URL.revokeObjectURL(url), 10_000)
}

export type OwnerAsk = { title: string; body: ReactNode; action: string; run: (password: string, code: string | undefined) => Promise<void> }

export function OwnerDialog({ ask, close }: { ask: OwnerAsk; close: () => void }) {
  const { me } = useSession()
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
      await ask.run(password, askCode ? code : undefined)
      setPassword('')
      close()
    } catch (err) {
      setBusy(false)
      setCode('')
      if (err instanceof Failed && err.code === 'wrong_password') setProblems({ password: t('That isn’t your password. Try again.') })
      else if (codeAsked(err)) { setAskCode(true); setProblems({ code: codeProblem(err) }) }
      else setFailure(why(err))
      setTimeout(() => focusInvalid(form.current))
    }
  }
  return (
    <Dialog title={ask.title} size="sm" onClose={close} description={ask.body}>
      <form ref={form} className="ui-dialog-form" noValidate onSubmit={submit}>
        <input type="text" hidden readOnly autoComplete="username" value={me?.name ?? ''} />
        <Field label={t('Your password')} required error={problems.password}>
          <Input type="password" value={password} onChange={(e) => setPassword(e.target.value)} maxLength={LIMITS.Confirmation.password.maxLength} autoComplete="current-password" autoFocus />
        </Field>
        {askCode && <CodeField value={code} onChange={setCode} error={problems.code} />}
        {failure && <div className="error" role="alert">{failure}</div>}
        <div className="actions app-actions">
          <Button variant="ghost" onClick={close}>{t('Cancel')}</Button>
          <Button type="submit" variant="primary" busy={busy}>{ask.action}</Button>
        </div>
      </form>
    </Dialog>
  )
}
