// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the signed-in profile skips and hears about. Each profile has its own, saved as it is changed.
import { t } from '../../../i18n'
import { Select, Switch } from '../../../ui/Field'
import { toast } from '../../../ui/Toast'
import { changeMyPreferences, getMyPreferences, type PreferencesChange } from '../../api/client.generated'
import { useChanges } from '../../events'
import { useReload } from '../../forms'
import { isGrownUp } from '../../people/rules'
import { useMe, useSession } from '../../session'
import { LoadFailed, Row, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import { useHashTarget } from '../form'
import { ContentFilterRows } from './ContentFilterRows'
import { SKIPS } from './skip.fields'

export function SkipAndContent() {
  const { http } = useSession()
  const me = useMe()
  const { value: p, failed, reload, set } = useReload(() => getMyPreferences(http))
  useChanges(['me'], reload)
  useHashTarget(!!p)
  if (!p) return failed ? <LoadFailed what={t('Skipping')} why={why(failed)} retry={reload} /> : <Spinner />
  const change = async (c: PreferencesChange) => {
    try { set(await changeMyPreferences(http, c)) } catch (e) { toast(why(e), { tone: 'danger' }); reload() }
  }
  return (
    <>
      <Section title={t('Skipping')} desc={t('What the player skips by itself, for the profile signed in here. It follows you to your other devices and is saved straight away.')}>
        {SKIPS.map((s) => (
          <div key={s.key} id={s.id} className="sf-field">
            <Row label={s.title()} desc={s.desc()}><Switch label={s.title()} checked={p.autoSkip[s.key]} onChange={(v) => void change({ autoSkip: { [s.key]: v } })} /></Row>
          </div>
        ))}
      </Section>
      <Section title={t('Autoplay')}>
        <div id="playback-still-watching" className="sf-field">
          <Row label={t('Are you still watching?')} desc={t('Asked after this many episodes in a row that started by themselves, with nothing pressed.')}>
            <Select value={String(p.stillWatching)} options={[{ value: '0', label: t('Off') }, ...[2, 3, 5].map((n) => ({ value: String(n), label: t('After {n} episodes', { n }) }))]} onChange={(e) => void change({ stillWatching: Number(e.target.value) })} />
          </Row>
        </div>
      </Section>
      {isGrownUp(me.role) && (
        <Section title={t('Content filters')} desc={t('What to do about parts of a video, for the profile signed in here. Titles only have these when their .wittyinfo file marks them.')}>
          <ContentFilterRows value={p.contentFilters} change={(c) => void change({ contentFilters: c })} />
        </Section>
      )}
    </>
  )
}
