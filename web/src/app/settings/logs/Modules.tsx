// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState } from 'react'
import { list, t, tn, tx } from '../../../i18n'
import { IconClose, IconPlug } from '../../../icons'
import { Button, LinkButton } from '../../../ui/Button'
import { EmptyState } from '../../../ui/EmptyState'
import { Select, Switch } from '../../../ui/Field'
import { toast } from '../../../ui/Toast'
import { changeLogSettings, type LogModule, type LogSettings } from '../../api/client.generated'
import { useSession } from '../../session'
import { Row, Section } from '../../ui/parts'
import { why } from '../../words'
import { LEVELS } from './shared'

function recent(m: LogModule): string {
  const bad = [m.errors > 0 && tn('{count} error', '{count} errors', m.errors), m.warnings > 0 && tn('{count} warning', '{count} warnings', m.warnings)].filter(Boolean) as string[]
  if (bad.length) return t('Recently: {what}', { what: list(bad) })
  return m.lines > 0 ? tn('Recently: {count} line, no problems', 'Recently: {count} lines, no problems', m.lines) : t('Nothing logged recently')
}

// The server takes a module's whole logging at once: what isn't being changed is sent as it is.
type Change = (m: LogModule, level: string, topics: string[], said: string) => void

function Card({ m, busy, change }: { m: LogModule; busy: boolean; change: Change }) {
  const [open, setOpen] = useState(false)
  const on = m.topics.length
  return (
    <li className={'lg-mod' + (m.missing ? ' gone' : '')}>
      <div className="lg-mod-top">
        <div className="lg-file-text">
          <b>
            {m.name}{m.version && <span className="lg-mod-ver"> {m.version}</span>}
            {m.new && <span className="set-badge lg-new-mod">{t('New')}</span>}
            {m.missing && <span className="lg-gone-tag">{t('No longer installed')}</span>}
          </b>
          <span>{recent(m)}</span>
        </div>
        <Select aria-label={t('How much {module} logs', { module: m.name })} value={m.level || ''} disabled={busy}
          onChange={(e) => change(m, e.target.value, m.topics, e.target.value ? tx(LEVELS.find((l) => l.value === e.target.value)?.label) : t('Same as its area'))}
          options={[{ value: '', label: t('Same as its area') }, ...LEVELS.map((l) => ({ value: l.value, label: tx(l.label) }))]} />
      </div>
      <div className="lg-actions">
        <LinkButton size="sm" variant="ghost" to={`?module=${encodeURIComponent(m.id)}`}>{t('Show what this module logged')}</LinkButton>
        {m.offers.length > 0 && (
          <Button size="sm" variant="ghost" aria-expanded={open} onClick={() => setOpen(!open)}>
            {on > 0 ? tn('Advanced ({count} on)', 'Advanced ({count} on)', on) : t('Advanced')}
          </Button>
        )}
      </div>
      {open && (
        <div className="lg-topics">
          {m.offers.map((o) => (
            <Row key={o.id} label={tx(o.label)} desc={tx(o.description)}>
              <Switch label={`${m.name}: ${tx(o.label)}`} checked={m.topics.includes(o.id)} disabled={busy}
                onChange={(v) => change(m, m.level || '', v ? [...m.topics, o.id] : m.topics.filter((x) => x !== o.id), v ? t('{topic} on', { topic: tx(o.label) }) : t('{topic} off', { topic: tx(o.label) }))} />
            </Row>
          ))}
        </div>
      )}
    </li>
  )
}

// Each module's own logging: a level, and for those that have them, kinds of detail that can be turned on without
// making the rest of it detailed too.
export function Modules({ view, onView }: { view: LogSettings; onView: (v: LogSettings) => void }) {
  const { http } = useSession()
  const [busy, setBusy] = useState('')
  const fresh = view.modules.filter((m) => m.new)
  const change: Change = async (m, level, topics, said) => {
    setBusy(m.id)
    try {
      onView(await changeLogSettings(http, { modules: [{ id: m.id, level, topics }] }))
      toast(t('{module}: {change}', { module: m.name, change: said }))
    } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy('') }
  }
  const dismiss = async () => {
    try { onView(await changeLogSettings(http, { modulesSeen: true })) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  return (
    <Section title={t('Modules')} desc={t('How much each module writes down. A module follows the level of its area unless you choose otherwise. Changes work straight away, with no restart.')}>
      <div className="app-pad">
        {fresh.length > 0 && (
          <div className="lg-mod-notice" role="status">
            <span>{fresh.length === 1
              ? t('A new module was found: {name}. Its logging is ready below.', { name: fresh[0].name })
              : t('New modules were found: {names}. Their logging is ready below.', { names: list(fresh.map((m) => m.name)) })}</span>
            <Button size="sm" variant="ghost" icon={<IconClose />} onClick={() => void dismiss()}>{t('Dismiss')}</Button>
          </div>
        )}
        {view.modules.length === 0
          ? <EmptyState icon={<IconPlug />} title={t('No modules found')} text={t('Modules appear here as soon as the server notices them.')} />
          : <ul className="lg-mods">{view.modules.map((m) => <Card key={m.id} m={m} busy={busy === m.id} change={change} />)}</ul>}
      </div>
    </Section>
  )
}
