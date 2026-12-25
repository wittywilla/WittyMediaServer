// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useState } from 'react'
import { t, tn } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input, Select } from '../../ui/Field'
import { getItem, listCollections, listItems, type Item } from '../api/client.generated'
import { useReload } from '../forms'
import { useSession } from '../session'
import { why } from '../words'
import { ruleOf, withRule, type Exceptions, type List, type Rule } from './titleRules'

const listOf = (item: Item): List => (item.kind === 'show' ? 'showIds' : 'itemIds')
const titleOf = (item: Item) => (item.year ? `${item.title} (${item.year})` : item.title)
// How many already named titles are looked up by name.
const NAMED = 100

/** Titles and collections always or never allowed, whatever the other limits say. */
export function ExceptionRows({ value, set }: { value: Exceptions; set: (x: Exceptions) => void }) {
  const { http } = useSession()
  const collections = useReload(() => listCollections(http))
  const [query, setQuery] = useState('')
  const [found, setFound] = useState<Item[]>([])
  const [failure, setFailure] = useState('')
  const [names, setNames] = useState<Record<string, string>>({})

  useEffect(() => {
    const q = query.trim()
    setFailure('')
    if (q.length < 2) { setFound([]); return }
    let on = true
    const timer = window.setTimeout(() => {
      listItems(http, { search: q, limit: 12 }).then((p) => { if (on) setFound(p.items.filter((i) => i.kind !== 'season' && i.kind !== 'episode')) }, (e) => { if (on) setFailure(why(e)) })
    }, 300)
    return () => { on = false; window.clearTimeout(timer) }
  }, [query, http])

  const named: { list: List; id: string; rule: Rule }[] = (['allowed', 'blocked'] as const).flatMap((rule) =>
    (['showIds', 'itemIds'] as const).flatMap((list) => (value[rule][list] ?? []).map((id) => ({ list, id, rule }))))
  const wanted = named.slice(0, NAMED).map((n) => n.id).filter((id) => !(id in names)).join(',')
  useEffect(() => {
    if (!wanted) return
    let on = true
    void Promise.all(wanted.split(',').map((id) => getItem(http, id).then((i) => [id, titleOf(i)], () => [id, t('A title that can’t be read')])))
      .then((read) => { if (on) setNames((was) => ({ ...was, ...Object.fromEntries(read) })) })
    return () => { on = false }
  }, [wanted, http])

  const choose = (item: Item, rule: Rule) => { setNames((was) => ({ ...was, [item.id]: titleOf(item) })); set(withRule(value, listOf(item), item.id, rule)) }
  const rules = [{ value: '', label: t('No rule') }, { value: 'allowed', label: t('Always allow') }, { value: 'blocked', label: t('Never show') }]
  // A collection made from a rule has no list of titles to go by.
  const lists = collections.value?.collections.filter((c) => c.kind === 'manual') ?? []

  return (
    <>
      <Field label={t('Search for a title or show')} hint={t('Always allow or never show it, whatever its rating.')}>
        <Input type="search" value={query} onKeyDown={(e) => { if (e.key === 'Enter') e.preventDefault() }} onChange={(e) => setQuery(e.target.value)} autoComplete="off" />
      </Field>
      {failure && <div className="error" role="alert">{failure}</div>}
      <p className="sr-only" role="status">{query.trim().length >= 2 ? tn('{count} title found', '{count} titles found', found.length) : ''}</p>
      {found.map((item) => (
        <Field key={item.id} label={titleOf(item)}>
          <Select value={ruleOf(value, listOf(item), item.id)} onChange={(e) => choose(item, e.target.value as Rule)} options={rules} />
        </Field>
      ))}
      {named.length > 0 && (
        <ul>
          {named.map((n) => (
            <li key={n.rule + n.list + n.id}>
              {n.rule === 'allowed' ? t('Always allowed') : t('Never shown')}: {names[n.id] ?? '…'}{' '}
              <Button size="sm" variant="ghost" aria-label={t('Remove the rule for {title}', { title: names[n.id] ?? n.id })} onClick={() => set(withRule(value, n.list, n.id, ''))}>{t('Remove')}</Button>
            </li>
          ))}
        </ul>
      )}
      {collections.failed && !collections.value && <div className="error" role="alert">{t('Your collections couldn’t be read, so their rules stay as they are.')}</div>}
      {lists.map((c) => (
        <Field key={c.id} label={t('Collection: {name}', { name: c.name })}>
          <Select value={ruleOf(value, 'collectionIds', c.id)} onChange={(e) => set(withRule(value, 'collectionIds', c.id, e.target.value as Rule))} options={rules} />
        </Field>
      ))}
    </>
  )
}
