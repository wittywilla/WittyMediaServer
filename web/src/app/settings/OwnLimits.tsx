// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState, type FormEvent } from 'react'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { changeMyLimits, getMyLimits, type MyLimits, type MyLimitsChange } from '../api/client.generated'
import { CONSENT_FIELDS, useConsent, type ConsentField } from '../Consent'
import { useChanges } from '../events'
import { useFormState, useReload } from '../forms'
import { useSession } from '../session'
import { LoadFailed, Row, Section, Spinner } from '../ui/parts'
import { why } from '../words'
import { AgeRows, ageOf, rulesOf, TimeRows, timeOf } from './limits'

// What a kids' or guest account is held to, on its own device, where a parent may change the screen time and the age limit
// with their PIN or password. Everything else about it is changed on a parent's own device.
export function OwnLimits() {
  const { http } = useSession()
  const mine = useReload(() => getMyLimits(http))
  useChanges(['me', 'accounts'], mine.reload)
  const [open, setOpen] = useState(false)
  const l = mine.value
  const minutes = (s: number) => t('{n} min', { n: Math.round(s / 60) })
  return (
    <Section title={t('Your limits')} desc={t('Set by whoever looks after your account.')}
      actions={l && <Button size="sm" onClick={() => setOpen(true)}>{t('Change, with a parent')}</Button>}>
      {!l ? (mine.failed ? <LoadFailed what={t('Your limits')} why={why(mine.failed)} retry={mine.reload} /> : <Spinner />) : <>
        <Row label={t('Highest age rating')}>{l.ages ? l.ages.age : t('No limit')}</Row>
        <Row label={t('Screen time today')}>{l.screenTime.allowanceSeconds === undefined ? minutes(l.screenTime.usedSeconds) : t('{used} of {all}', { used: minutes(l.screenTime.usedSeconds), all: minutes(l.screenTime.allowanceSeconds) })}</Row>
        {open && <ParentDialog mine={l} close={() => setOpen(false)} saved={mine.reload} />}
      </>}
    </Section>
  )
}

function ParentDialog({ mine, close, saved }: { mine: MyLimits; close: () => void; saved: () => void }) {
  const { http } = useSession()
  const [ages, setAges] = useState(ageOf(mine.ages, false))
  const [time, setTime] = useState(timeOf(mine.time))
  const consent = useConsent(mine.parentsPinSet)
  const f = useFormState<ConsentField | 'time'>()
  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (f.busy) return
    const rules = rulesOf(time)
    if (!f.check({ ...consent.found(), ...(rules ? {} : { time: t('Minutes a day are a whole number from 0 to 1440.') }) })) return
    const body: MyLimitsChange = { time: rules, maxAge: ages.on ? Number(ages.age) : -1, ...consent.body() }
    void f.send([...CONSENT_FIELDS, 'time'], async () => {
      await changeMyLimits(http, body)
      consent.forget(); saved(); close(); toast(t('Limits saved'))
    }, consent.refused)
  }
  return (
    <Dialog title={t('Limits, for a parent')} size="wide" className="set-modal" onClose={close} description={t('Changes this profile’s screen time and age limit. Everything else is in Settings, on a parent’s own device.')}>
      <form ref={f.form} className="ui-dialog-form" noValidate autoComplete="off" onSubmit={submit}>
        <AgeRows title={t('Limit by age rating')} desc={t('Hides titles rated for an older age.')} value={ages} set={setAges} ageOnly />
        <TimeRows value={time} set={setTime} problem={f.problems.time} />
        {consent.fields(f.problems)}
        {f.failure && <div className="error" role="alert">{f.failure}</div>}
        <div className="actions app-actions">
          <Button variant="ghost" onClick={close}>{t('Cancel')}</Button>
          <Button type="submit" variant="primary" busy={f.busy}>{t('Save limits')}</Button>
        </div>
      </form>
    </Dialog>
  )
}
