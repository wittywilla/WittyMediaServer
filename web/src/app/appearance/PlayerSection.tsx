// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Playing and moving on this device, and the choices of this kind that follow a profile everywhere.

import { t } from '../../i18n'
import { setTvMode, useTvMode } from '../../tvmode/mode'
import { LinkButton } from '../../ui/Button'
import { Segmented } from '../../ui/Choice'
import { DENSITIES, setDensity, useDensity, type Density } from '../../ui/density'
import { Switch } from '../../ui/Field'
import { toast } from '../../ui/Toast'
import { changeMyInterface, getMyInterface, type InterfaceChange } from '../api/client.generated'
import { useChanges } from '../events'
import { useReload } from '../forms'
import { useSession } from '../session'
import { LoadFailed, Row, Section, Spinner } from '../ui/parts'
import { why } from '../words'

export function PlayerSection() {
  const { http } = useSession()
  const { value, failed, reload, set } = useReload(() => getMyInterface(http))
  useChanges(['me'], reload)
  const density = useDensity()
  const tv = useTvMode()
  const names: Record<Density, string> = { comfortable: t('Comfortable'), compact: t('Compact'), spacious: t('Spacious') }
  const change = async (c: InterfaceChange) => {
    try { set(await changeMyInterface(http, c)) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  return (
    <Section id="player" title={t('Playing on this device')} desc={t('How this device shows and plays things.')}>
      <Row label={t('Video quality')} desc={t('The picture size videos play at here, at home and away.')}>
        <LinkButton to="/settings/quality">{t('Choose quality…')}</LinkButton>
      </Row>
      <Row label={t('Spacing')} desc={t('How closely things sit on this device. Touch screens keep their full-size buttons.')}>
        <Segmented<Density> label={t('Spacing')} value={density} onChange={setDensity} options={DENSITIES.map((v) => ({ value: v, label: names[v] }))} />
      </Row>
      <Row label={t('TV mode')} desc={t('Laid out and driven with a remote or a controller, for a screen across the room. Only on this device.')}>
        <Switch label={t('TV mode')} checked={tv} onChange={(on) => setTvMode(on)} />
      </Row>
      {failed && !value ? <LoadFailed what={t('Your choices')} why={why(failed)} retry={reload} /> : !value ? <Spinner /> : (
        <>
          <Row label={t('Moving posters')} desc={t('Posters lean toward the pointer, or settle in as a remote reaches them. Follows you to your other devices.')}>
            <Switch label={t('Moving posters')} checked={value.posterTilt} onChange={(posterTilt) => void change({ posterTilt })} />
          </Row>
          <Row label={t('Key legend')} desc={t('The keys along the bottom of the screen. Off hides them; the keys still work. Follows you to your other devices.')}>
            <Switch label={t('Key legend')} checked={value.keyLegend} onChange={(keyLegend) => void change({ keyLegend })} />
          </Row>
          <Row label={t('Legal notices')} desc={t('At the foot of a page. Follows you to your other devices.')}>
            <Segmented label={t('Legal notices')} value={value.legalNotes} onChange={(legalNotes) => void change({ legalNotes })}
              options={[{ value: 'shown', label: t('Shown') }, { value: 'folded', label: t('Folded') }]} />
          </Row>
        </>
      )}
    </Section>
  )
}
