// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Whether the server may download logos for the names it shows. Nothing is downloaded until the owner agrees.
import { t, tn } from '../../../i18n'
import { Button } from '../../../ui/Button'
import { ask } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import { getLogoService, setLogoConsent, type LogoConsentInput } from '../../api/client.generated'
import { useChanges } from '../../events'
import { useReload } from '../../forms'
import { useSession } from '../../session'
import { LoadFailed, Row, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'

export function LogoSection() {
  const { http } = useSession()
  const { value, failed, reload, set } = useReload(() => getLogoService(http))
  useChanges(['server'], reload)
  const change = async (c: LogoConsentInput) => {
    try { set(await setLogoConsent(http, c)); toast(t('Saved')) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  const remove = async () => {
    if (await ask({ title: t('Stop downloading logos and remove them?'), body: t('The downloaded logos are deleted from this server. Your own stay.'), confirm: t('Remove'), danger: true }))
      await change({ accepted: false, removeDownloaded: true })
  }
  return (
    <Section id="metadata-logos" title={t('Logos')}>
      {!value ? (failed ? <LoadFailed what={t('Logos')} why={why(failed)} retry={reload} /> : <Spinner />) : (
        <Row label={t('Download logos')} desc={<>{t('Logos of studios and services, downloaded from {source}.', { source: value.source })} <a href={value.sourceUrl} target="_blank" rel="noreferrer">{t('What may be done with them')}</a>{value.counts && <> · {tn('{count} logo', '{count} logos', value.counts.found)}</>}</>}>
          {value.consent === 'yes'
            ? <><Button size="sm" onClick={() => void change({ accepted: false })}>{t('Stop downloading')}</Button><Button size="sm" variant="danger" onClick={() => void remove()}>{t('Remove downloaded logos')}</Button></>
            : <Button size="sm" variant="primary" onClick={() => void change({ accepted: true })}>{t('Agree and download')}</Button>}
        </Row>
      )}
    </Section>
  )
}
