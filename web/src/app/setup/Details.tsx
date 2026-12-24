// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState } from 'react'
import { t, tx } from '../../i18n'
import { Button } from '../../ui/Button'
import { Input, Switch } from '../../ui/Field'
import { toast } from '../../ui/Toast'
import { changeSettings, getLogoService, getSettings, setLogoConsent, testMetadataKey, type SettingsChange } from '../api/client.generated'
import { useReload } from '../forms'
import { useSession } from '../session'
import { LoadFailed, Row, Section, Spinner } from '../ui/parts'
import { why } from '../words'
import type { StepProps } from './more'

/** Where posters and details come from: the free sources, and the two that need a key of the owner's own. */
export function DetailsStep({ head, actions }: StepProps) {
  const { http } = useSession()
  const { value, set, failed, reload } = useReload(() => getSettings(http))
  const save = async (change: SettingsChange) => {
    try { set(await changeSettings(http, change)); return true } catch (e) { toast(why(e), { tone: 'danger' }); return false }
  }
  return (
    <section className="su-narrow">
      {head}
      {!value ? (failed ? <LoadFailed what={t('Settings')} why={why(failed)} retry={reload} /> : <Spinner />) : (
        <Section>
          <Row label={t('Look up shows on TVmaze')} desc={t('No key needed.')}>
            <Switch label={t('Look up shows on TVmaze')} checked={value.values.tvmaze === true} onChange={(tvmaze) => void save({ values: { tvmaze } })} />
          </Row>
          <Row label={t('Look up films on Wikidata and Wikipedia')} desc={t('No key needed. Used when there is no TMDB key.')}>
            <Switch label={t('Look up films on Wikidata and Wikipedia')} checked={value.values.wikidata === true} onChange={(wikidata) => void save({ values: { wikidata } })} />
          </Row>
          <Row label={t('Look up anime on AniList')} desc={t('No key needed.')}><span className="set-pill">{t('Always on')}</span></Row>
          {value.filmPosterNote && <p className="set-prose">{tx(value.filmPosterNote)}</p>}
          <Key name={t('TMDB key')} provider="tmdb" set={value.tmdbKeySet} save={(key) => save({ tmdbKey: key })} />
          <Key name={t('TheTVDB key')} provider="tvdb" set={value.tvdbKeySet} save={(key, pin) => save({ tvdbKey: key, ...(pin ? { tvdbPin: pin } : {}) })} withPin />
        </Section>
      )}
      {actions}
    </section>
  )
}

function Key({ name, provider, set, save, withPin }: { name: string; provider: string; set: boolean; save: (key: string, pin?: string) => Promise<boolean>; withPin?: boolean }) {
  const { http } = useSession()
  const [key, setKey] = useState('')
  const [pin, setPin] = useState('')
  const [said, setSaid] = useState('')
  const [busy, setBusy] = useState(false)
  const test = async () => {
    setBusy(true)
    setSaid('')
    try {
      const r = await testMetadataKey(http, { provider, key: key.trim(), ...(pin.trim() ? { pin: pin.trim() } : {}) })
      setSaid(r.ok ? t('The key works.') : r.error ?? t('The key didn’t work.'))
    } catch (e) { setSaid(why(e)) }
    setBusy(false)
  }
  return (
    <Row label={name} desc={<span role="status">{said || (set ? t('A key is saved.') : t('Optional. None is saved.'))}</span>} stack>
      <Input type="password" autoComplete="off" aria-label={name} value={key} onChange={(e) => { setKey(e.target.value); setSaid('') }} />
      {withPin && <Input type="password" autoComplete="off" aria-label={t('{name}: subscriber PIN, if you were given one', { name })} placeholder={t('PIN, if any')} value={pin} onChange={(e) => { setPin(e.target.value); setSaid('') }} />}
      <Button size="sm" busy={busy} disabled={!key.trim()} aria-label={t('Test {name}', { name })} onClick={() => void test()}>{t('Test')}</Button>
      <Button size="sm" disabled={!key.trim()} aria-label={t('Save {name}', { name })} onClick={() => void save(key.trim(), pin.trim() || undefined).then((ok) => { if (ok) { setKey(''); setPin(''); toast(t('Saved')) } })}>{t('Save')}</Button>
    </Row>
  )
}

/** Downloading logos, which nothing does until someone agrees. */
export function LogosStep({ head, actions }: StepProps) {
  const { http } = useSession()
  const logos = useReload(() => getLogoService(http))
  const [busy, setBusy] = useState(false)
  const answer = async (accepted: boolean, removeDownloaded?: boolean) => {
    setBusy(true)
    try { logos.set(await setLogoConsent(http, { accepted, removeDownloaded })); toast(t('Saved')) } catch (e) { toast(why(e), { tone: 'danger' }) }
    setBusy(false)
  }
  const v = logos.value
  return (
    <section className="su-narrow">
      {head}
      {!v ? (logos.failed ? <LoadFailed what={t('Logos')} why={why(logos.failed)} retry={logos.reload} /> : <Spinner />) : (
        <div className="set-card su-logos">
          <p>{t('The server can download the logos of studios, networks and channels. They belong to their owners.')}</p>
          <p className="muted">{v.source} · <a href={v.sourceUrl} target="_blank" rel="noopener noreferrer">{t('What may be done with them')}<span className="sr-only"> {t('(opens in a new tab)')}</span></a></p>
          <p role="status">{v.consent === 'yes' ? t('Logos are downloaded.') : v.consent === 'no' ? t('Logos are not downloaded.') : t('Nothing is downloaded until you agree.')}</p>
          <div className="su-row">
            <Button variant="primary" busy={busy} disabled={v.consent === 'yes'} onClick={() => void answer(true)}>{t('I understand: download the logos')}</Button>
            {v.consent === 'yes'
              ? <Button variant="danger" disabled={busy} onClick={() => void answer(false, true)}>{t('Stop and delete the downloaded logos')}</Button>
              : <Button disabled={busy} onClick={() => void answer(false)}>{t('Not now')}</Button>}
          </div>
        </div>
      )}
      {actions}
    </section>
  )
}
