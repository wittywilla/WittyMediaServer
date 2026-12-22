// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { list, t, tn, tx } from '../../../i18n'
import { IconPlug } from '../../../icons'
import { LinkButton } from '../../../ui/Button'
import { EmptyState } from '../../../ui/EmptyState'
import { Select, Switch } from '../../../ui/Field'
import { listModules } from '../../api/client.generated'
import { useChanges } from '../../events'
import { useReload } from '../../forms'
import { useSession } from '../../session'
import { Row, Section } from '../../ui/parts'
import type { Page } from './Logs'
import { moduleLink, moduleRows, type ModuleRow } from './model'
import { AMOUNTS, amountName } from './words'

function lately(m: ModuleRow): string {
  const bad = [m.errors > 0 && tn('{count} error', '{count} errors', m.errors), m.warnings > 0 && tn('{count} warning', '{count} warnings', m.warnings)].filter((x): x is string => !!x)
  if (bad.length) return t('Recently: {what}', { what: list(bad) })
  return m.lines > 0 ? tn('Recently: {count} line, no problems', 'Recently: {count} lines, no problems', m.lines) : t('Nothing logged recently')
}

// The kinds of extra detail a module has, each on or off without making the rest of it detailed too. One that is on but
// no longer offered can still be turned off.
function Topics({ module: m, save }: { module: ModuleRow; save: (topics: string[], said: string) => void }) {
  const offered = m.offers ?? []
  const topics = [...offered, ...m.topics.filter((id) => !offered.some((o) => o.id === id)).map((id) => ({ id, label: id, description: '' }))]
  if (!topics.length) return null
  return (
    <details className="lg-topics">
      <summary>{m.topics.length ? tn('Advanced ({count} on)', 'Advanced ({count} on)', m.topics.length) : t('Advanced')}</summary>
      {topics.map((topic) => {
        const name = tx(topic.label)
        return (
          <Row key={topic.id} label={<bdi>{name}</bdi>} desc={tx(topic.description) || t('Written down in more detail.')}>
            <Switch label={`${m.name}: ${name}`} checked={m.topics.includes(topic.id)}
              onChange={(on) => save(on ? [...m.topics, topic.id] : m.topics.filter((x) => x !== topic.id), on ? t('{topic} on', { topic: name }) : t('{topic} off', { topic: name }))} />
          </Row>
        )
      })}
    </details>
  )
}

// How much each module writes down, whatever its area does.
export function Modules({ view, change }: Page) {
  const { http } = useSession()
  // Their names, and which are still here. Without it they go by their own ids.
  const { value: installed, reload } = useReload(() => listModules(http))
  useChanges(['module'], reload)
  const rows = moduleRows(view.modules, installed?.modules ?? null)
  // The server takes a module's settings as a whole: what isn't sent along is taken away.
  const save = (m: ModuleRow, next: { level?: string; topics?: string[] }, said: string) =>
    void change({ modules: [{ id: m.id, level: next.level ?? m.level ?? '', topics: next.topics ?? m.topics }] }, t('{module}: {change}', { module: m.name, change: said }))
  return (
    <Section title={t('Modules')} desc={t('How much each module writes down. A module follows the level of its area unless you choose otherwise. Changes work straight away, with no restart.')}>
      {rows.length === 0 ? <EmptyState icon={<IconPlug />} title={t('No modules found')} text={t('Modules appear here once they’re installed.')} /> : (
        <ul className="lg-mods">
          {rows.map((m) => (
            <li key={m.id} className={'lg-mod' + (m.gone ? ' gone' : '')}>
              <div className="lg-mod-top">
                <div className="lg-file-text">
                  <b>{m.name}{m.version && <span className="lg-mod-ver"> {m.version}</span>}{m.gone && <span className="lg-gone-tag">{t('No longer installed')}</span>}</b>
                  <span>{lately(m)}</span>
                </div>
                <Select aria-label={t('How much {module} logs', { module: m.name })} value={m.level ?? ''}
                  options={[{ value: '', label: t('Same as its area') }, ...AMOUNTS.map((l) => ({ value: l, label: amountName(l) }))]}
                  onChange={(e) => save(m, { level: e.target.value }, e.target.value ? amountName(e.target.value) : t('Same as its area'))} />
              </div>
              <div className="lg-actions"><LinkButton size="sm" variant="ghost" to={moduleLink(m.id)} aria-label={t('Show what {module} logged', { module: m.name })}>{t('Show what this module logged')}</LinkButton></div>
              <Topics module={m} save={(topics, said) => save(m, { topics }, said)} />
            </li>
          ))}
        </ul>
      )}
    </Section>
  )
}
