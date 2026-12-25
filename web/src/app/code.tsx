// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { t } from '../i18n'
import { Field, Input } from '../ui/Field'
import { Failed } from './api/http'

/** The longest code: a recovery code, with room for spaces. */
export const CODE_LENGTH = 32

/** Whether a call was refused for want of a two-step sign-in code, or for a wrong one. */
export const codeAsked = (e: unknown) => e instanceof Failed && (e.code === 'code_needed' || e.code === 'code_wrong')

/** What to say on the code field after a refusal. */
export const codeProblem = (e: unknown) =>
  e instanceof Failed && e.code === 'code_wrong' ? t('That code isn’t right, or it has been used already.') : t('Type the code from your authenticator app.')

/** The code from an authenticator app, or a recovery code. Letters are allowed, for recovery codes. */
/** `fresh` is for setting up, when there are no recovery codes yet. */
export function CodeField({ value, onChange, error, autoFocus, fresh }: { value: string; onChange: (v: string) => void; error?: string; autoFocus?: boolean; fresh?: boolean }) {
  return (
    <Field label={t('Code')} required error={error} hint={fresh ? t('The six digits your authenticator app shows now.') : t('The six digits from your authenticator app, or one of your recovery codes.')}>
      <Input value={value} onChange={(e) => onChange(e.target.value)} maxLength={CODE_LENGTH} autoComplete="one-time-code" autoCapitalize="off" spellCheck={false} autoFocus={autoFocus} />
    </Field>
  )
}
