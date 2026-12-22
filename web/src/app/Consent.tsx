// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState } from 'react'
import { t } from '../i18n'
import { Button } from '../ui/Button'
import { Field, Input } from '../ui/Field'
import { LIMITS } from './api/client.generated'
import { Failed } from './api/http'
import { CodeField, codeAsked, codeProblem } from './code'

// A parent agrees on the child's own device: with the parents' PIN, or with the name and password of someone who looks
// after the account. Typed there, sent once, and never kept.

export type ConsentField = 'parentsPin' | 'name' | 'password' | 'code'
type Problems = Partial<Record<ConsentField, string>>
export const CONSENT_FIELDS: ConsentField[] = ['parentsPin', 'name', 'password', 'code']

export function useConsent(pinSet: boolean) {
  const [byPin, setByPin] = useState(pinSet)
  const [pin, setPin] = useState('')
  const [name, setName] = useState('')
  const [password, setPassword] = useState('')
  const [code, setCode] = useState('')
  const [askCode, setAskCode] = useState(false)
  return {
    /** What is missing, before anything is sent. */
    found(): Problems {
      if (byPin) return /^[0-9]{4,12}$/.test(pin) ? {} : { parentsPin: t('The PIN is four to twelve digits.') }
      return {
        ...(name.trim() ? {} : { name: t('Type a name to sign in with.') }), ...(password ? {} : { password: t('Type their password.') }),
        ...(askCode && !code.trim() ? { code: t('Type the code from your authenticator app.') } : {}),
      }
    },
    body: () => (byPin ? { parentsPin: pin } : { name: name.trim(), password, ...(askCode ? { code } : {}) }),
    /** What a refusal says beside a field, when it is about the consent. */
    refused(e: unknown): Problems | undefined {
      if (codeAsked(e)) { setAskCode(true); return { code: codeProblem(e) } }
      if (!(e instanceof Failed)) return undefined
      if (e.code === 'wrong_pin') return { parentsPin: t('That isn’t the parents’ PIN. Try again.') }
      if (e.code === 'wrong_password') return { password: t('That name or password isn’t right. Try again.') }
      return undefined
    },
    forget() { setPin(''); setPassword(''); setCode('') },
    fields: (problems: Problems, autoFocus?: boolean) => (
      <>
        {byPin
          ? <Field label={t('The parents’ PIN')} required error={problems.parentsPin}>
            <Input type="password" inputMode="numeric" value={pin} onChange={(e) => setPin(e.target.value.replace(/\D/g, ''))} maxLength={LIMITS.ExtraTimeRequest.parentsPin.maxLength} autoComplete="off" autoFocus={autoFocus} />
          </Field>
          : <>
            <Field label={t('The name a parent signs in with')} required error={problems.name}>
              <Input value={name} onChange={(e) => setName(e.target.value)} maxLength={LIMITS.ExtraTimeRequest.name.maxLength} autoComplete="off" autoCapitalize="off" spellCheck={false} autoFocus={autoFocus} />
            </Field>
            <Field label={t('Their password')} required error={problems.password}>
              <Input type="password" value={password} onChange={(e) => setPassword(e.target.value)} maxLength={LIMITS.ExtraTimeRequest.password.maxLength} autoComplete="off" />
            </Field>
            {askCode && <CodeField value={code} onChange={setCode} error={problems.code} />}
          </>}
        {pinSet && <Button size="sm" variant="ghost" onClick={() => setByPin(!byPin)}>{byPin ? t('Use a parent’s password instead') : t('Use the parents’ PIN instead')}</Button>}
      </>
    ),
  }
}
