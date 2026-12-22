// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState, type FormEvent } from 'react'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input, Select } from '../../ui/Field'
import { Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { getStreamLimits, LIMITS, setStreamLimits, type Account, type StreamLimits } from '../api/client.generated'
import { useFormState, useReload } from '../forms'
import { useSession } from '../session'
import { LoadFailed, Spinner } from '../ui/parts'
import { why } from '../words'
import { kbpsOf } from './rules'

const HEIGHTS = [2160, 1440, 1080, 720, 480, 360]

/** The most an account may stream: for administrators. */
export function StreamDialog({ account, close }: { account: Account; close: () => void }) {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => getStreamLimits(http, account.id))
  return (
    <Dialog title={t('Streaming limits for {name}', { name: account.displayName || account.name })} size="sm" onClose={close} description={t('The most this account may stream, on every device. It holds from the next thing it plays.')}>
      {failed && !value ? <LoadFailed what={t('Streaming limits')} why={why(failed)} retry={reload} /> : !value ? <Spinner /> : <StreamForm account={account} now={value} close={close} />}
    </Dialog>
  )
}

function StreamForm({ account, now, close }: { account: Account; now: StreamLimits; close: () => void }) {
  const { http } = useSession()
  const [height, setHeight] = useState(now.maxHeight)
  const [rate, setRate] = useState(now.maxKbps ? String(now.maxKbps / 1000) : '')
  const f = useFormState<'rate'>()
  const max = LIMITS.StreamLimits.maxKbps.maximum
  const heights = height && !HEIGHTS.includes(height) ? [...HEIGHTS, height].sort((a, b) => b - a) : HEIGHTS
  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (f.busy) return
    const kbps = kbpsOf(rate, max)
    if (!f.check(kbps === undefined ? { rate: t('Type a number from 0 to {max}.', { max: max / 1000 }) } : {})) return
    void f.send(['rate'], async () => {
      await setStreamLimits(http, account.id, { maxHeight: height, maxKbps: kbps! })
      close(); toast(t('Limits saved'))
    })
  }
  return (
    <form ref={f.form} className="ui-dialog-form" noValidate onSubmit={submit}>
      <Field label={t('Highest picture')}>
        <Select value={String(height)} onChange={(e) => setHeight(Number(e.target.value))} options={[{ value: '0', label: t('No limit') }, ...heights.map((h) => ({ value: String(h), label: t('{n} lines', { n: h }) }))]} />
      </Field>
      <Field label={t('Most data, in megabits a second')} hint={t('Picture and sound together. Left empty, no limit.')} error={f.problems.rate}>
        <Input inputMode="decimal" value={rate} onChange={(e) => setRate(e.target.value)} />
      </Field>
      {f.failure && <div className="error" role="alert">{f.failure}</div>}
      <div className="actions app-actions">
        <Button variant="ghost" onClick={close}>{t('Cancel')}</Button>
        <Button type="submit" variant="primary" busy={f.busy}>{t('Save')}</Button>
      </div>
    </form>
  )
}
