// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Setup's question about streaming listings (WEB-628): off until the owner reads and ticks every statement and there is a
// TMDB key, which is what they are looked up with. Leaving them off is what Continue does.

import { useState, type FormEvent } from 'react'
import { language, t, tk, tx } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input, Select } from '../../ui/Field'
import { changeSettings, getListings, getSettings, setListings, testMetadataKey, type ListingStatus } from '../api/client.generated'
import { Note } from '../edit/Note'
import { REGIONS, regionName } from '../edit/regions.ts'
import { useReload } from '../forms'
import { useSession } from '../session'
import { LoadFailed, Spinner, Tick } from '../ui/parts'
import { why } from '../words'
import { allTicked } from './statements.ts'
import type { StepProps } from './more'

// The server names each statement it wants accepted; these are their words.
const WORDS: Record<string, string> = {
  'not-streaming': tk('Nothing streams from these services. This server plays only the files already on it. No account with any service is used or needed, and listing a title doesn’t give anyone access to it there.'),
  'no-affiliation': tk('WittyMediaServer has no connection with any streaming service. Their names appear only to say which of your own titles they list. They haven’t made, approved or checked this.'),
  'may-be-wrong': tk('Listings can be out of date or wrong, and depend on the region I choose. They’re dated wherever they appear. They come from JustWatch, through TMDB, whose terms apply and don’t allow commercial use.'),
  'sends-titles': tk('My server will send TMDB the names or TMDB ids of the titles in my movie and TV libraries, using my own TMDB key, about once every two weeks. No files and nothing about me are sent.'),
}

export function ListingsStep({ head, actions }: StepProps) {
  const { http } = useSession()
  const all = useReload(async () => {
    const [status, settings] = await Promise.all([getListings(http), getSettings(http)])
    return { status, hasKey: settings.tmdbKeySet }
  })
  const v = all.value
  return (
    <section className="su-narrow">
      {head}
      {!v ? (all.failed ? <LoadFailed what={t('Streaming listings')} why={why(all.failed)} retry={all.reload} /> : <Spinner />)
        : <Question status={v.status} hasKey={v.hasKey} changed={(status, hasKey) => all.set({ status, hasKey })} />}
      {actions}
    </section>
  )
}

const guess = () => {
  try { const r = new Intl.Locale(navigator.language).region; return r && REGIONS.includes(r) ? r : 'US' } catch { return 'US' }
}

function Question({ status, hasKey, changed }: { status: ListingStatus; hasKey: boolean; changed: (s: ListingStatus, hasKey: boolean) => void }) {
  const { http } = useSession()
  const [ticked, setTicked] = useState<string[]>([])
  const [region, setRegion] = useState(status.enabled ? status.region : guess)
  const [key, setKey] = useState('')
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState('')
  const run = async (work: () => Promise<void>) => {
    setBusy(true); setFailure('')
    try { await work() } catch (e) { setFailure(why(e)) }
    setBusy(false)
  }
  const saveKey = (e: FormEvent) => {
    e.preventDefault()
    if (!key.trim() || busy) return
    void run(async () => {
      const r = await testMetadataKey(http, { provider: 'tmdb', key: key.trim() })
      if (!r.ok) { setFailure(r.error ?? t('The key didn’t work.')); return }
      await changeSettings(http, { tmdbKey: key.trim() })
      setKey('')
      changed(status, true)
    })
  }
  const turn = (enabled: boolean) => void run(async () => {
    changed(await setListings(http, { enabled, region, ...(enabled ? { accepted: ticked } : {}) }), hasKey)
    if (!enabled) setTicked([])
  })

  if (status.enabled) {
    return (
      <>
        <p role="status">{t('On, for {region}. Your titles are being checked in the background.', { region: regionName(status.region, language()) })}</p>
        {failure && <div className="error" role="alert">{failure}</div>}
        <Button busy={busy} onClick={() => turn(false)}>{t('Turn it off')}</Button>
        <Note kind="listings" />
      </>
    )
  }
  return (
    <>
      {!hasKey ? (
        <form onSubmit={saveKey}>
          <Field label={t('Your TMDB key')} hint={t('The lists come through TMDB, which gives you a free key.')}>
            <Input type="password" autoComplete="off" spellCheck={false} value={key} onChange={(e) => setKey(e.target.value)} />
          </Field>
          <Button type="submit" busy={busy} disabled={!key.trim()}>{t('Check and save this key')}</Button>
        </form>
      ) : <p role="status">{t('Your TMDB key is saved.')}</p>}
      <div className="su-ticks">
        {status.statements.map((id) => <Tick key={id} checked={ticked.includes(id)} title={WORDS[id] ? tx(WORDS[id]) : id}
          onChange={(on) => setTicked((was) => (on ? [...was, id] : was.filter((x) => x !== id)))} />)}
      </div>
      <Field label={t('Country')} hint={t('Lists differ from one country to the next.')}>
        <Select value={region} onChange={(e) => setRegion(e.target.value)} options={REGIONS.map((r) => ({ value: r, label: regionName(r, language()) }))} />
      </Field>
      {failure && <div className="error" role="alert">{failure}</div>}
      <Button variant="primary" busy={busy} disabled={!hasKey || !allTicked(status.statements, ticked, WORDS)} onClick={() => turn(true)}>{t('Turn on streaming listings')}</Button>
      <Note kind="listings" />
    </>
  )
}
