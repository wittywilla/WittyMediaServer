// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What the signed-in profile skips and hears about. Each profile has its own, saved as it is changed.
import { t } from '../../../i18n'
import { Select, Switch } from '../../../ui/Field'
import { toast } from '../../../ui/Toast'
import { changeMyPreferences, getMyPreferences, type PreferencesChange } from '../../api/client.generated'
import { useChanges } from '../../events'
import { useReload } from '../../forms'
import { useSession } from '../../session'
import { LoadFailed, Row, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import { useHashTarget } from '../form'
import { CATEGORIES, SKIPS } from './skip.fields'

export function SkipAndContent() {
  const { http } = useSession()
  const { value: p, failed, reload, set } = useReload(() => getMyPreferences(http))
  useChanges(['me'], reload)
  useHashTarget(!!p)
  if (!p) return failed ? <LoadFailed what={t('Skipping')} why={why(failed)} retry={reload} /> : <Spinner />
  const change = async (c: PreferencesChange) => {
    try { set(await changeMyPreferences(http, c)) } catch (e) { toast(why(e), { tone: 'danger' }); reload() }
  }
  const acts = [{ value: 'play', label: t('Play it') }, { value: 'warn', label: t('Warn me') }, { value: 'mute', label: t('Mute it') }, { value: 'skip', label: t('Skip it') }]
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
      <Section title={t('Content')} desc={t('What to do about parts of a video someone marked, for the profile signed in here. Videos without marks play as they are.')}>
        {CATEGORIES.map((c) => (
          <div key={c.key} id={c.id} className="sf-field">
            <Row label={c.title()}><Select value={p.content[c.key]} options={acts} onChange={(e) => void change({ content: { [c.key]: e.target.value } })} /></Row>
          </div>
        ))}
        <div id="playback-content-strength" className="sf-field">
          <Row label={t('Only when it is at least')} desc={t('Milder marked parts play as they are.')}>
            <Select value={p.content.atLeast} options={[{ value: 'any', label: t('Any strength') }, { value: 'moderate', label: t('Moderate') }, { value: 'strong', label: t('Strong') }]} onChange={(e) => void change({ content: { atLeast: e.target.value } })} />
          </Row>
        </div>
      </Section>
    </>
  )
}
