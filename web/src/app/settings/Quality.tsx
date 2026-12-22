// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState } from 'react'
import { Link } from 'react-router-dom'
import { t } from '../../i18n'
import { Select } from '../../ui/Field'
import { toast } from '../../ui/Toast'
import { getMyStreaming, getStreamLimits, setMyStreaming, type StreamingChoice } from '../api/client.generated'
import { useReload } from '../forms'
import { choiceOf, deviceChoice, entryOf, setDeviceChoice, type Where } from '../player/quality'
import { forgetStreaming, limitWords, qualityOptions } from '../player/streaming'
import { useMe, useSession } from '../session'
import { LoadFailed, PageHead, Row, Section, Spinner } from '../ui/parts'
import { why } from '../words'

// The size and data rate videos play at: for the account, which every device and app follows, and for this browser alone.
function Choice({ label, value, auto, custom, here, onChange }: { label: string; value: string; auto: string; custom?: StreamingChoice; here?: boolean; onChange: (v: string) => void }) {
  const options = qualityOptions(auto)
  // Limits that aren't one of these (set by another app, or a title's own size picked in the player on this device):
  // shown as they are, and kept until something else is chosen.
  if (value === 'custom' && custom) options.push({ value, label: here ? t('{quality} (picked in the player)', { quality: limitWords(custom) }) : t('{quality} (set in another app)', { quality: limitWords(custom) }) })
  return <Select aria-label={label} value={value} options={options} onChange={(e) => onChange(e.target.value)} />
}

// The most this account's own streams are made to. Only an administrator may ask.
function OwnCap({ id }: { id: string }) {
  const { http } = useSession()
  const { value } = useReload(() => getStreamLimits(http, id))
  if (!value) return null
  return (
    <Row label={t('Your profile')} desc={<>{t('Each account’s own limit is set under')} <Link to="/settings/people">{t('People')}</Link>.</>}>
      {value.maxHeight || value.maxKbps ? limitWords(value) : t('No limit')}
    </Row>
  )
}

export function Quality() {
  const me = useMe()
  const { http } = useSession()
  const mine = useReload(() => getMyStreaming(http))
  const [device, setDevice] = useState({ home: deviceChoice('home'), away: deviceChoice('away') })
  const head = <PageHead title={t('Video quality')} desc={t('The picture size and amount of data videos play at. The player’s settings change it for this device while you watch.')} />
  if (!mine.value) return <>{head}{mine.failed ? <LoadFailed what={t('This page')} why={why(mine.failed)} retry={mine.reload} /> : <Spinner />}</>
  const now = mine.value
  const save = async (where: Where, entry: string) => {
    if (entry === 'custom') return
    const prefs = { ...now.prefs, [where]: choiceOf(entry) }
    mine.set({ ...now, prefs })
    try { await setMyStreaming(http, prefs); toast(t('Saved')) } catch (e) { toast(why(e), { tone: 'danger' }) }
    forgetStreaming()
    mine.reload()
  }
  const keep = (where: Where, entry: string) => { if (entry === 'custom') return; setDeviceChoice(where, entry); setDevice({ ...device, [where]: entry }) }
  const auto = t('Auto (recommended)'), follow = t('Follow my account')
  return (
    <>
      {head}
      <Section title={t('Your account')} desc={t('Every device and app you sign in on follows these, unless the device has its own below.')}>
        <Row label={t('At home')} desc={t('On the same network as the server. Auto plays the file as it is wherever it can.')}>
          <Choice label={t('Video quality at home')} value={entryOf(now.prefs.home)} auto={auto} custom={now.prefs.home} onChange={(v) => void save('home', v)} />
        </Row>
        <Row label={t('Away from home')} desc={t('Over the internet: a lower setting saves mobile data and keeps playing smooth on a slow connection.')}>
          <Choice label={t('Video quality away from home')} value={entryOf(now.prefs.away)} auto={auto} custom={now.prefs.away} onChange={(v) => void save('away', v)} />
        </Row>
      </Section>
      <Section title={t('This device')} desc={t('Saved in this browser only.')}>
        <Row label={t('At home')}>
          <Choice label={t('Video quality on this device at home')} value={entryOf(choiceOf(device.home))} custom={choiceOf(device.home)} here auto={follow} onChange={(v) => keep('home', v)} />
        </Row>
        <Row label={t('Away from home')}>
          <Choice label={t('Video quality on this device away from home')} value={entryOf(choiceOf(device.away))} custom={choiceOf(device.away)} here auto={follow} onChange={(v) => keep('away', v)} />
        </Row>
      </Section>
      <Section title={t('Limits')} desc={t('What the server allows. Your choices never go above these.')}>
        {me.role === 'admin' && <OwnCap id={me.id} />}
        <Row label={t('Away from home, for everyone')}>{limitWords(now.awayLimits)}</Row>
      </Section>
    </>
  )
}
