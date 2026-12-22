// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A library's naming rules, in the order they run: how a path reads, where to look its title up, what tags it gets,
// and whether what it fits is a bonus feature. They can be tried on the library's files before they are saved.

import { useState } from 'react'
import { t, tn } from '../../../i18n'
import { IconDown, IconPlus, IconTrash, IconUp } from '../../../icons'
import { Button, IconButton } from '../../../ui/Button'
import { EmptyState } from '../../../ui/EmptyState'
import { Field, Input, Select, Switch } from '../../../ui/Field'
import { toast } from '../../../ui/Toast'
import { getMatchRules, setMatchRules, tryMatchRules, type MatchRule, type MatchRuleTry } from '../../api/client.generated'
import { useReload } from '../../forms'
import { useSession } from '../../session'
import { LoadFailed, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import { canSaveRules, newRule, rulesToSend, tagsOf } from './logic'

/** How many of the tried files are listed. */
const SHOWN = 50
const EXTRAS: [string, () => string][] = [
  ['', () => t('No')], ['trailer', () => t('Trailer')], ['featurette', () => t('Featurette')], ['behind-the-scenes', () => t('Behind the scenes')],
  ['deleted-scene', () => t('Deleted scene')], ['interview', () => t('Interview')], ['short', () => t('Short')], ['other', () => t('Other')],
]
// The contract's own set (library-scan.yaml, MatchRule.lookup): everywhere, nowhere, or one source by its short name.
const LOOKUPS = ['auto', 'none', 'tmdb', 'tvdb', 'tvmaze', 'wikidata', 'anilist']
/** The sources as they call themselves. */
const SOURCES: Record<string, string> = { tmdb: 'TMDB', tvdb: 'TheTVDB', tvmaze: 'TVmaze', wikidata: 'Wikidata', anilist: 'AniList' }

export function Rules({ library }: { library: string }) {
  if (!library) return <EmptyState title={t('Choose a library first')} text={t('Each library has naming rules of its own. Pick one above.')} />
  return <LibraryRules key={library} library={library} />
}

function LibraryRules({ library }: { library: string }) {
  const { http } = useSession()
  const { value, failed, reload, set } = useReload(() => getMatchRules(http, { library }))
  const [now, setNow] = useState<MatchRule[] | null>(null)
  const [busy, setBusy] = useState('')
  const [tried, setTried] = useState<MatchRuleTry[] | null>(null)
  const saved = value?.rules
  const rules = now ?? saved
  if (failed && !rules) return <LoadFailed what={t('The naming rules')} why={why(failed)} retry={reload} />
  if (!rules || !saved) return <Spinner />

  const change = (i: number, part: Partial<MatchRule>) => setNow(rules.map((r, at) => (at === i ? { ...r, ...part } : r)))
  const move = (i: number, by: number) => { const next = [...rules]; const [r] = next.splice(i, 1); next.splice(i + by, 0, r); setNow(next) }
  const filled = rules.every((r) => r.pattern.trim() !== '')
  const run = async (what: string, go: () => Promise<void>) => {
    setBusy(what)
    try { await go() } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy('') }
  }
  const tryThem = () => run('try', async () => { setTried((await tryMatchRules(http, { library, rules: rulesToSend(rules) })).matches) })
  const save = () => run('save', async () => { set(await setMatchRules(http, { library, rules: rulesToSend(rules) })); setNow(null); toast(t('Naming rules saved')) })

  return (
    <>
      <Section title={t('Naming rules')} desc={t('For folders named in a way of their own. Write how a path reads with {title}, {year}, {edition} and {any}, and * for anything within a folder name, such as Folder/{year} - {title}. They apply to new and changed files at the next scan.')}
        actions={<Button icon={<IconPlus />} onClick={() => setNow([...rules, newRule()])}>{t('Add a rule')}</Button>}>
        {rules.length === 0 ? <p className="mx-hint">{t('This library has no naming rules: its files are read the usual way.')}</p> : rules.map((r, i) => {
          const n = i + 1
          return (
            <div key={i} className="mx-rule" role="group" aria-label={t('Rule {n}', { n })}>
              <Field label={t('How the path reads')}>
                <Input dir="ltr" value={r.pattern} onChange={(e) => change(i, { pattern: e.target.value })} maxLength={400} spellCheck={false} autoCapitalize="off" />
              </Field>
              <Field label={t('Where to look')}>
                <Select value={r.lookup || 'auto'} onChange={(e) => change(i, { lookup: e.target.value })}
                  options={LOOKUPS.map((v) => ({ value: v, label: v === 'auto' ? t('Look everywhere') : v === 'none' ? t('Don’t look it up') : t('Only {source}', { source: SOURCES[v] ?? v }) }))} />
              </Field>
              <Field label={t('Add tags')} hint={t('With commas between.')}>
                <Input value={(r.tags || []).join(', ')} onChange={(e) => change(i, { tags: e.target.value.split(',').map((x) => x.trimStart()) })} onBlur={(e) => change(i, { tags: tagsOf(e.target.value) })} maxLength={400} />
              </Field>
              <Field label={t('These are bonus features')}>
                <Select value={r.extra || ''} onChange={(e) => change(i, { extra: e.target.value })} options={EXTRAS.map(([value, label]) => ({ value, label: label() }))} />
              </Field>
              <div className="mx-rule-acts">
                <Switch checked={r.enabled !== false} onChange={(v) => change(i, { enabled: v })} label={t('Rule {n} is on', { n })} />
                <IconButton label={t('Move rule {n} up', { n })} disabled={i === 0} onClick={() => move(i, -1)}><IconUp /></IconButton>
                <IconButton label={t('Move rule {n} down', { n })} disabled={i === rules.length - 1} onClick={() => move(i, 1)}><IconDown /></IconButton>
                <IconButton label={t('Remove rule {n}', { n })} onClick={() => setNow(rules.filter((_, at) => at !== i))}><IconTrash /></IconButton>
              </div>
            </div>
          )
        })}
        <div className="mx-acts mx-tried">
          <Button busy={busy === 'try'} disabled={!rules.length || !filled} onClick={() => void tryThem()}>{t('Try them')}</Button>
          <Button variant="primary" busy={busy === 'save'} disabled={!canSaveRules(saved, rules)} onClick={() => void save()}>{t('Save the rules')}</Button>
          {now && <Button variant="ghost" onClick={() => { setNow(null); setTried(null) }}>{t('Discard')}</Button>}
        </div>
      </Section>
      {tried && (
        <Section title={t('What they would do')} desc={t('Nothing is changed by trying.')}>
          {tried.length === 0 ? <p className="mx-hint" role="status">{t('This library has no files to try them on.')}</p> : (
            <>
              <p className="mx-hint" role="status">{tn('{count} file fits a rule', '{count} files fit a rule', tried.filter((x) => x.result.matched).length)}</p>
              <ul className="mx-list">
                {tried.slice(0, SHOWN).map((x) => (
                  <li key={x.file} className="mx-item mx-row">
                    <div className="mx-open">
                      <span className="mx-file" dir="ltr">{x.file}</span>
                      <span>{x.result.matched
                        ? <><bdi>{x.result.title}{x.result.year ? ` (${x.result.year})` : ''}</bdi>{x.result.extra ? ' · ' + (EXTRAS.find(([v]) => v === x.result.extra)?.[1]() ?? x.result.extra) : ''}{x.result.tags?.length ? ' · ' + x.result.tags.join(', ') : ''}{x.result.rule ? ' · ' + t('Rule {n}', { n: x.result.rule }) : ''}</>
                        : <span className="mx-hint">{t('No rule fits')}</span>}</span>
                    </div>
                  </li>
                ))}
              </ul>
            </>
          )}
        </Section>
      )}
    </>
  )
}
