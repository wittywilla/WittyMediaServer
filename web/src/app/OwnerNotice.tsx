// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useState, type FormEvent } from 'react'
import { t } from '../i18n'
import { Button, LinkButton } from '../ui/Button'
import { Field, Input, Textarea } from '../ui/Field'
import { Notice } from '../ui/Notice'
import { toast } from '../ui/Toast'
import { acknowledgeLegalNotice, getLegalAcknowledgement, getLegalNotices, LIMITS, setOwnerNotice, type OwnerNotice as Owner } from './api/client.generated'
import { useFormState, useReload } from './forms'
import { useSession } from './session'
import { Row, Section } from './ui/parts'
import { why } from './words'

// What whoever runs this server tells the people using it, at the top of the Legal page for anyone who can reach the
// server; and the form an administrator writes it in. Plain text, drawn as text.
export function OwnerNotice() {
  const { http, me } = useSession()
  const notices = useReload(() => getLegalNotices(http))
  const owner = notices.value?.owner
  if (!owner) return null
  return (
    <>
      {(owner.notice || owner.contact) && (
        <Section id="this-server" title={t('From this server’s owner')} desc={t('Written by whoever runs this server, not by the WittyMediaServer project.')}>
          {owner.notice && <p className="set-prose app-owner-words" dir="auto">{owner.notice}</p>}
          {owner.contact && <Row label={t('Contact')}><bdi>{owner.contact}</bdi></Row>}
        </Section>
      )}
      {me?.role === 'admin' && <OwnerForm key={owner.notice + owner.contact} owner={owner} saved={notices.reload} />}
    </>
  )
}

function OwnerForm({ owner, saved }: { owner: Owner; saved: () => void }) {
  const { http } = useSession()
  const [notice, setNotice] = useState(owner.notice)
  const [contact, setContact] = useState(owner.contact)
  const f = useFormState<'notice' | 'contact'>()
  const submit = (e: FormEvent) => {
    e.preventDefault()
    if (f.busy || !f.check({})) return
    void f.send(['notice', 'contact'], async () => { await setOwnerNotice(http, { notice, contact }); saved(); toast(t('Saved')) })
  }
  return (
    <Section id="owner-form" title={t('Your notice for people using this server')} desc={t('Only you see this form. What you write appears at the top of this page for everyone, including people who aren’t signed in, so don’t write anything you want kept private. It’s shown as plain text.')}>
      <form ref={f.form} className="ui-dialog-form app-pad" noValidate onSubmit={submit}>
        <Field label={t('Your notice')} hint={t('For example, house rules, who may use this server, or how to reach you about something on it. Rules that apply to you depend on where you live.')} error={f.problems.notice}>
          <Textarea rows={4} maxLength={LIMITS.OwnerNotice.notice.maxLength} value={notice} onChange={(e) => setNotice(e.target.value)} />
        </Field>
        <Field label={t('Contact')} hint={t('An address or other way to reach you. Optional.')} error={f.problems.contact}>
          <Input maxLength={LIMITS.OwnerNotice.contact.maxLength} value={contact} onChange={(e) => setContact(e.target.value)} autoComplete="off" />
        </Field>
        {f.failure && <div className="error" role="alert">{f.failure}</div>}
        <div><Button type="submit" variant="primary" busy={f.busy} disabled={notice === owner.notice && contact === owner.contact}>{t('Save')}</Button></div>
      </form>
    </Section>
  )
}

// An administrator reads what they take on, once for each version of the words: said at the top of Home and Settings until
// they say they have. The server keeps when. "Later" only puts it away until the app is next opened in this tab: it
// records nothing.
const LATER = 'wms.legalLater.'
// Kept in memory too, for a browser that refuses storage.
const putOff = new Set<string>()
const isPutOff = (id: string) => { try { return putOff.has(id) || sessionStorage.getItem(LATER + id) === '1' } catch { return putOff.has(id) } }
const putAway = (id: string) => { putOff.add(id); try { sessionStorage.setItem(LATER + id, '1') } catch { /* the set has it */ } }

export function LegalBanner() {
  const { http, me } = useSession()
  const who = String(me?.id ?? '')
  const [later, setLater] = useState(() => isPutOff(who))
  const [words, setWords] = useState<{ ack: string; page: string } | null>(null)
  const [busy, setBusy] = useState(false)
  useEffect(() => {
    if (later) return
    let on = true
    getLegalAcknowledgement(http).then((a) => (a.needed ? getLegalNotices(http) : null)).then((n) => { if (on && n) setWords(n) }, () => { /* asked again on the next visit */ })
    return () => { on = false }
  }, [http, later])
  if (!words || later) return null
  const read = async () => {
    setBusy(true)
    try { await acknowledgeLegalNotice(http); setWords(null) } catch (e) { toast(why(e), { tone: 'danger' }); setBusy(false) }
  }
  return (
    <div className="upd-banner legal-banner">
      <Notice tone="info" title={t('Before you share this server')} action={
        <div className="upd-banner-actions">
          <Button variant="primary" size="sm" busy={busy} onClick={() => void read()}>{t('I’ve read this')}</Button>
          <LinkButton size="sm" to={words.page}>{t('Read the legal page')}</LinkButton>
          <Button variant="ghost" size="sm" onClick={() => { putAway(who); setLater(true) }}>{t('Later')}</Button>
        </div>
      }><span className="legal-banner-words" title={words.ack}>{words.ack}</span></Notice>
    </div>
  )
}
