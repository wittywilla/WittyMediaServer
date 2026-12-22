// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useState } from 'react'
import { num, t, tx } from '../../../i18n'
import { fileSizeText } from '../../../sizeText'
import { Button } from '../../../ui/Button'
import { toast } from '../../../ui/Toast'
import { getLogSummary, type FolderSpace, type LogCategory, type LogSummary } from '../../api/client.generated'
import { useReload } from '../../forms'
import { kindName } from '../../roles'
import { CopyByHand } from '../../screens/CopyByHand'
import { copyText } from '../../screens/files'
import { useSession } from '../../session'
import { LoadFailed, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import { amountName, spanText } from './words'

const folderName = (role: string): string => {
  switch (role) {
    case 'data': return t('Data folder')
    case 'logs': return t('Log folder')
    case 'crash': return t('Crash reports')
    case 'other': return t('Another folder')
    default: return role
  }
}
const space = (f: FolderSpace): string => {
  if (f.error) return f.error
  return f.free === undefined || f.total === undefined ? '–' : t('{free} free of {total}', { free: fileSizeText(f.free), total: fileSizeText(f.total) })
}

// What a report starts with: what this server is and what it runs on.
export function Summary({ categories }: { categories: LogCategory[] }) {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => getLogSummary(http))
  const [byHand, setByHand] = useState('')
  const copy = async () => {
    const text = JSON.stringify(value, null, 2)
    if (await copyText(text)) toast(t('Copied')); else setByHand(text)
  }
  return (
    <Section title={t('Summary')} desc={t('What a report starts with. It holds no passwords, but it does name your folders.')} actions={value && <Button size="sm" onClick={() => void copy()}>{t('Copy the summary')}</Button>}>
      {failed && !value ? <LoadFailed what={t('Summary')} why={why(failed)} retry={reload} /> : !value ? <Spinner /> : <Facts s={value} categories={categories} />}
      {byHand && <CopyByHand text={byHand} onClose={() => setByHand('')} />}
    </Section>
  )
}

function Facts({ s, categories }: { s: LogSummary; categories: LogCategory[] }) {
  const mb = (n?: number) => (n ? fileSizeText(n * 1024 * 1024) : '')
  const usual = new Map(categories.map((c) => [c.id, c]))
  // Only the areas that aren't at the level they start at.
  const changed = s.logLevels.filter((l) => usual.has(l.area) && usual.get(l.area)!.default !== l.level)
  const facts: [string, string][] = [
    [t('Version'), s.version],
    [t('Running for'), spanText(s.uptimeSec)],
    [t('System'), [s.system.os, s.system.release, s.system.arch].filter(Boolean).join(' ')],
    [t('Processor'), [s.system.cpu, `×${num(s.system.cores)}`].filter(Boolean).join(' ')],
    ...(s.system.memoryMB ? [[t('Memory'), mb(s.system.memoryMB)] as [string, string]] : []),
    ...(s.system.gpus?.length ? [[t('Graphics'), s.system.gpus.join(', ')] as [string, string]] : []),
    ...(s.system.container ? [[t('In a container'), t('Yes')] as [string, string]] : []),
    ...s.libraries.map((l) => [kindName(l.kind), num(l.count)] as [string, string]),
    ...changed.map((l) => [t('Logging: {area}', { area: tx(usual.get(l.area)!.label) }), amountName(l.level)] as [string, string]),
  ]
  return (
    <>
      <dl className="app-facts">{facts.map(([k, v]) => <div key={k}><dt>{k}</dt><dd>{v}</dd></div>)}</dl>
      <ul className="lg-files">{s.folders.map((f, i) => <li key={i}><div className="lg-file-text"><b>{folderName(f.role)}</b><span>{f.path}</span></div><span className="lg-part-size">{space(f)}</span></li>)}</ul>
    </>
  )
}
