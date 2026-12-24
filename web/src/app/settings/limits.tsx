// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { t } from '../../i18n'
import { Field, Input, Select, Switch } from '../../ui/Field'
import { LIMITS, type Limits, type RatedKind, type RatingGuide, type TimeRules } from '../api/client.generated'
import { Row } from '../ui/parts'

// The parts of an account's limits that are changed in two places: by whoever looks after it, and by a parent on its own
// device. As they are typed, and as the server takes them.

export type Age = { on: boolean; age: string; unrated: boolean }
const AGES = Array.from({ length: LIMITS.AgeLimit.age.maximum - LIMITS.AgeLimit.age.minimum + 1 }, (_, i) => String(i + LIMITS.AgeLimit.age.minimum))
/** The ages most families choose between, each with a name. */
export const AGE_LEVELS = [0, 7, 10, 13, 16]
export const ageName = (age: number): string => {
  switch (age) {
    case 0: return t('Little kids')
    case 7: return t('Kids {age}+', { age })
    case 10: return t('Older kids {age}+', { age })
    case 13: return t('Teens {age}+', { age })
    case 16: return t('Older teens {age}+', { age })
    default: return String(age)
  }
}
export const ageOf = (limit: Limits['ages'], unrated: boolean): Age => ({ on: !!limit, age: String(limit?.age ?? 12), unrated: limit?.unrated ?? unrated })

// The ratings an age lets through, as the server's country writes them: "G, PG, TV-Y". Empty when that country's aren't known.
export function passes(guide: RatingGuide | undefined, kinds: RatedKind[], age: number): string {
  const boards = guide?.systems.filter((s) => (!s.country || s.country === guide.country) && s.kinds.some((k) => kinds.includes(k))) ?? []
  return [...new Set(boards.flatMap((s) => s.ratings.filter((r) => r.age <= age).map((r) => r.label)))].join(', ')
}

// An age limit (`ageOnly` without the last of these): whether there is one, the highest age, and whether titles with no rating pass.
export function AgeRows({ title, desc, value, set, ageOnly, guide, kinds }: { title: string; desc: string; value: Age; set: (a: Age) => void; ageOnly?: boolean; guide?: RatingGuide; kinds?: RatedKind[] }) {
  const through = kinds ? passes(guide, kinds, Number(value.age)) : ''
  return (
    <>
      <Row label={title} desc={desc}><Switch label={title} checked={value.on} onChange={(on) => set({ ...value, on })} /></Row>
      {value.on && (
        <>
          <Row label={t('Highest age rating')} desc={through ? t('Lets through {ratings}. A rating for a higher age is hidden.', { ratings: through }) : t('A rating for a higher age is hidden.')}>
            <Select value={value.age} onChange={(e) => set({ ...value, age: e.target.value })} options={AGES.map((a) => ({ value: a, label: AGE_LEVELS.includes(Number(a)) ? `${a} (${ageName(Number(a))})` : a }))} />
          </Row>
          {!ageOnly && <Row label={t('Allow titles with no rating')} desc={t('Off hides what has no rating, since nobody has said it is fit.')}>
            <Switch label={t('Allow titles with no rating')} checked={value.unrated} onChange={(unrated) => set({ ...value, unrated })} />
          </Row>}
        </>
      )}
    </>
  )
}

export type Time = { on: boolean; school: string; weekend: string; from: string; schoolNight: string; weekendUntil: string; episodes: string }
export const timeOf = (rules: Limits['time']): Time => ({
  on: !!rules, school: String(rules?.schoolDayMinutes ?? 0), weekend: String(rules?.weekendMinutes ?? 0),
  from: rules?.from ?? '', schoolNight: rules?.schoolNightUntil ?? '', weekendUntil: rules?.weekendUntil ?? '',
  episodes: String(rules?.episodesADay ?? 0),
})
const minutesOf = (text: string): number | undefined => {
  const n = Number(text.trim() || '0')
  return Number.isInteger(n) && n >= 0 && n <= 1440 ? n : undefined
}

/** What was typed, as rules: none when it is off, and undefined when a number of minutes isn't one. */
export function rulesOf(time: Time): TimeRules | undefined {
  if (!time.on) return {}
  const school = minutesOf(time.school), weekend = minutesOf(time.weekend)
  const episodes = Number(time.episodes.trim() || '0')
  if (school === undefined || weekend === undefined || !Number.isInteger(episodes) || episodes < 0 || episodes > 100) return undefined
  return {
    ...(school ? { schoolDayMinutes: school } : {}), ...(weekend ? { weekendMinutes: weekend } : {}),
    ...(time.from ? { from: time.from } : {}), ...(time.schoolNight ? { schoolNightUntil: time.schoolNight } : {}),
    ...(time.weekendUntil ? { weekendUntil: time.weekendUntil } : {}),
    ...(episodes ? { episodesADay: episodes } : {}),
  }
}

export function TimeRows({ value, set, problem }: { value: Time; set: (time: Time) => void; problem?: string }) {
  return (
    <>
      <Row label={t('Limit screen time')} desc={t('How long it may play each day, and between which hours. Counted by the server, on every device.')}>
        <Switch label={t('Limit screen time')} checked={value.on} onChange={(on) => set({ ...value, on })} />
      </Row>
      {value.on && <>
        {problem && <div className="error" role="alert">{problem}</div>}
        <Field label={t('Minutes on a school day')} hint={t('Monday to Friday. 0 is no daily limit: only the hours apply.')}>
          <Input inputMode="numeric" value={value.school} onChange={(e) => set({ ...value, school: e.target.value })} />
        </Field>
        <Field label={t('Minutes at the weekend')} hint={t('Saturday and Sunday.')}>
          <Input inputMode="numeric" value={value.weekend} onChange={(e) => set({ ...value, weekend: e.target.value })} />
        </Field>
        <Field label={t('Episodes a day')} hint={t('No more episodes are started after this many. 0 is no limit. Extra time lifts it while it runs.')}>
          <Input inputMode="numeric" value={value.episodes} onChange={(e) => set({ ...value, episodes: e.target.value })} />
        </Field>
        <Field label={t('Not before')} hint={t('Left empty, the day starts at 6:00 when there is a bedtime.')}>
          <Input type="time" value={value.from} onChange={(e) => set({ ...value, from: e.target.value })} />
        </Field>
        <Field label={t('Bedtime before a school day')} hint={t('Sunday to Thursday evenings.')}>
          <Input type="time" value={value.schoolNight} onChange={(e) => set({ ...value, schoolNight: e.target.value })} />
        </Field>
        <Field label={t('Bedtime at the weekend')} hint={t('Friday and Saturday evenings.')}>
          <Input type="time" value={value.weekendUntil} onChange={(e) => set({ ...value, weekendUntil: e.target.value })} />
        </Field>
      </>}
    </>
  )
}
