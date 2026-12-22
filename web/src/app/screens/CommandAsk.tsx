// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What a command asks before it runs (admin-screens.md, "confirm", "reauth", "phrase"): its question; the person's password,
// and their sign-in code for passwordAndCode, sent as params.confirm; and a phrase (such as the server's name) typed out
// before the button works. One dialog for all of them, so a remote and a screen reader meet the same thing.

import { useState } from 'react'
import { t, tx } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input } from '../../ui/Field'
import { Dialog } from '../../ui/Overlay'
import type { Action } from '../../sdui/screens'

/** What goes with a command's own params: what was asked first, and the ID of the file sent for it. */
export type Given = { confirm?: { password: string; code?: string }; upload?: string }

export function CommandAsk({ action, done }: { action: Action; done: (given: Given | null) => void }) {
  const [password, setPassword] = useState('')
  const [code, setCode] = useState('')
  const [phrase, setPhrase] = useState('')
  const reauth = action.reauth === 'password' || action.reauth === 'passwordAndCode'
  const withCode = action.reauth === 'passwordAndCode'
  const ready = (!reauth || password !== '') && (!withCode || code !== '') && (!action.phrase || phrase === action.phrase)
  const go = () => { if (ready) done(reauth ? { confirm: { password, ...(withCode ? { code } : {}) } } : {}) }
  return (
    <Dialog alert size="sm" title={tx(action.confirm) || t('Are you sure?')} onClose={() => done(null)}
      actions={<>
        <Button variant="ghost" onClick={() => done(null)}>{t('Cancel')}</Button>
        <Button variant="danger" disabled={!ready} onClick={go}>{t('Continue')}</Button>
      </>}>
      <form className="sdui-ask" onSubmit={(e) => { e.preventDefault(); go() }}>
        {reauth && <Field label={t('Your password')}>
          <Input type="password" autoComplete="current-password" autoFocus value={password} onChange={(e) => setPassword(e.target.value)} spellCheck={false} />
        </Field>}
        {withCode && <Field label={t('Sign-in code')}>
          <Input inputMode="numeric" autoComplete="one-time-code" value={code} onChange={(e) => setCode(e.target.value.replace(/\D/g, ''))} />
        </Field>}
        {action.phrase && <Field label={t('Type “{phrase}” to go on', { phrase: action.phrase })}>
          <Input autoFocus={!reauth} value={phrase} onChange={(e) => setPhrase(e.target.value)} spellCheck={false} autoCorrect="off" autoCapitalize="off" autoComplete="off" />
        </Field>}
        <button type="submit" hidden />
      </form>
    </Dialog>
  )
}
