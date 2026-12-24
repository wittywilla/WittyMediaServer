// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The hardware encoders as the server found them, and the ways of using the graphics chip.
import { useEffect, useState } from 'react'
import { t } from '../../../i18n'
import { Button } from '../../../ui/Button'
import { Switch } from '../../../ui/Field'
import { getSystem, type HardwareEncoder, type SystemFacts } from '../../api/client.generated'
import { useSession } from '../../session'
import { Spinner } from '../../ui/parts'
import { why } from '../../words'
import './server.css'

function status(h: HardwareEncoder, done: boolean): string {
  if (!h.compiled) return t('Not included in this FFmpeg build')
  if (h.working) return (h.device ? t('Working on this machine ({device})', { device: h.device }) : t('Working on this machine')) + (h.noCap && h.capReason ? ' ' + h.capReason : '')
  if (h.reason) return h.reason
  if (!h.tested) return done ? t('Not supported on this operating system') : t('Testing…')
  return t('Not found on this machine')
}

export function HardwareEncoders({ value, onChange }: { value: string; onChange: (v: string) => void }) {
  const { http } = useSession()
  const [facts, setFacts] = useState<SystemFacts | null>(null)
  const [failed, setFailed] = useState('')
  const [again, setAgain] = useState(0)
  useEffect(() => {
    let live = true, timer = 0
    const load = () => getSystem(http).then((f) => {
      if (!live) return
      setFacts(f); setFailed('')
      // Only until the first test has finished.
      if (!f.hwTested) timer = window.setTimeout(load, 2000)
    }, (e) => { if (live) setFailed(why(e)) })
    void load()
    return () => { live = false; window.clearTimeout(timer) }
  }, [http, again])
  if (failed) return <div role="alert">{failed} <Button size="sm" onClick={() => setAgain(again + 1)}>{t('Try again')}</Button></div>
  if (!facts) return <Spinner />
  // Never chosen: every encoder that works here.
  const on = new Set(value === 'auto' ? facts.hardware.filter((h) => h.compiled && h.working).map((h) => h.name) : value.split(',').filter(Boolean))
  const toggle = (name: string, want: boolean) => onChange(facts.hardware.map((h) => h.name).filter((n) => (n === name ? want : on.has(n))).join(','))
  const first = facts.hardware.find((h) => h.compiled && h.working && on.has(h.name))
  return (
    <div className="srv-hw">
      {facts.hwTested && <p role="status">{first ? t('New streams use {encoder}.', { encoder: first.label }) : t('New streams use the processor.')}</p>}
      <ul className="srv-list">
        {facts.hardware.map((h) => {
          const usable = h.compiled && h.working
          return (
            <li key={h.name}>
              <label className="srv-check">
                <input type="checkbox" disabled={!usable} checked={usable && on.has(h.name)} onChange={(e) => toggle(h.name, e.target.checked)} />
                <span><b>{h.label}</b> <code>{h.name}</code><span className="srv-muted">{status(h, facts.hwTested)}</span></span>
              </label>
            </li>
          )
        })}
      </ul>
      {value !== 'auto' && <Button size="sm" variant="ghost" onClick={() => onChange('auto')}>{t('Use every one that works')}</Button>}
      {facts.hwProblem && <p className="set-note bad" role="alert">{facts.hwProblem}</p>}
      <h3>{t('Graphics')}</h3>
      <p className="srv-muted">{facts.graphics || t('Nothing reported')}</p>
      {facts.gpus.length > 0 && (
        <>
          <h3>{t('Graphics devices found')}</h3>
          <ul className="srv-list">
            {facts.gpus.map((g) => (
              <li key={g.path}>
                <code>{g.path}</code> {[g.vendor && g.vendor !== 'other' ? g.vendor : '', g.driver, g.group >= 0 ? t('group {n}', { n: g.group }) : ''].filter(Boolean).join(', ')}
                <span className={'set-note ' + (g.usable ? 'ok' : 'bad')}> {g.usable ? t('The server can use it') : g.problem}</span>
                {g.fix && <span className="srv-muted">{g.fix}</span>}
              </li>
            ))}
          </ul>
        </>
      )}
      {facts.container && <p className="srv-muted">{t('In a container, the graphics chip has to be passed in to it.')}</p>}
    </div>
  )
}

const PATHS = () => [
  { id: 'pipeline:cuda', label: t('Decode and resize on an NVIDIA chip') },
  { id: 'pipeline:qsv', label: t('Decode and resize with Quick Sync') },
  { id: 'pipeline:vaapi', label: t('Decode and resize with VA-API') },
  { id: 'pipeline:videotoolbox', label: t('Decode and resize with VideoToolbox') },
  { id: 'tonemap:libplacebo', label: t('Turn HDR into an ordinary picture on the chip') },
]

export function GraphicsPaths({ off, onChange }: { off: string[]; onChange: (v: string[]) => void }) {
  return (
    <ul className="srv-list">
      {PATHS().map((p) => (
        <li key={p.id} className="srv-line">
          <span>{p.label} <code>{p.id}</code></span>
          <Switch label={p.label} checked={!off.includes(p.id)} onChange={(use) => onChange(use ? off.filter((x) => x !== p.id) : [...off, p.id])} />
        </li>
      ))}
    </ul>
  )
}
