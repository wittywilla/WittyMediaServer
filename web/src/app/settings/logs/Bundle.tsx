// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useId, useState } from 'react'
import { num, t, tn, tx } from '../../../i18n'
import { fileSizeText } from '../../../sizeText'
import { Button } from '../../../ui/Button'
import { Segmented } from '../../../ui/Choice'
import { Switch } from '../../../ui/Field'
import { Notice } from '../../../ui/Notice'
import { downloadLogBundlePath, previewLogBundle, type BundlePreview, type BundleReplaced, type LogCategory } from '../../api/client.generated'
import { BASE } from '../../api/http'
import { saveFile } from '../../screens/files'
import { useSession } from '../../session'
import { LoadFailed, Row, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import { Summary } from './Summary'

const DAYS = [1, 3, 7, 14]

function replacedText({ kind, count }: BundleReplaced): string {
  switch (kind) {
    case 'path': return tn('{count} file path', '{count} file paths', count)
    case 'folder': return tn('{count} folder', '{count} folders', count)
    case 'title': return tn('{count} title', '{count} titles', count)
    case 'library': return tn('{count} library name', '{count} library names', count)
    case 'user': return tn('{count} account name', '{count} account names', count)
    case 'ip': return tn('{count} IP address', '{count} IP addresses', count)
    case 'host': return tn('{count} computer or web name', '{count} computer and web names', count)
    case 'address': return tn('{count} web address', '{count} web addresses', count)
    case 'mac': return tn('{count} network card address', '{count} network card addresses', count)
    case 'email': return tn('{count} email address', '{count} email addresses', count)
    // A kind a later server adds: its own word is all there is.
    default: return `${kind}: ${num(count)}`
  }
}

// One ZIP for whoever helps: what goes in it, what is taken out of it, and the download.
export function Bundle({ categories }: { categories: LogCategory[] }) {
  const { http } = useSession()
  const [days, setDays] = useState('3')
  const [sanitize, setSanitize] = useState(true)
  const [preview, setPreview] = useState<BundlePreview | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const [n, setN] = useState(0)
  const label = useId()
  useEffect(() => {
    let on = true
    setPreview(null); setFailed(null)
    previewLogBundle(http, { days: Number(days), sanitize }).then((p) => { if (on) setPreview(p) }, (e) => { if (on) setFailed(e) })
    return () => { on = false }
  }, [http, days, sanitize, n])
  return (
    <>
      <Section title={t('Download logs')} desc={t('One ZIP file for someone helping you: recent logs, crash reports and a summary of this server. It’s made when you ask, and sent to nobody. You decide who sees it.')}>
        <div className="lg-go">
          <span className="lg-go-toggle"><Switch checked={sanitize} onChange={setSanitize} labelledBy={label} /><b id={label}>{t('Sanitize for sharing')}</b></span>
          <Button variant="primary" onClick={() => saveFile(BASE + downloadLogBundlePath({ days: Number(days), sanitize }))}>{t('Download logs as ZIP')}</Button>
        </div>
        {sanitize
          ? <p className="lg-go-note">{t('Names, addresses, paths and titles are replaced with placeholders such as {example}. The same thing keeps the same number throughout, so what happened to it can still be followed.', { example: '[path-3]' })}</p>
          : <Notice tone="warn" title={t('This copy isn’t sanitized')}>{t('It holds your folder and file names, account names and network addresses. Keep it for yourself, or read through it before you pass it on. Passwords and tokens are still taken out.')}</Notice>}
        <Row label={t('How far back')}>
          <Segmented label={t('How far back')} value={days} onChange={setDays} options={DAYS.map((d) => ({ value: String(d), label: tn('{count} day', '{count} days', d) }))} />
        </Row>
      </Section>
      <Section title={t('What will be in it')}>
        {failed ? <LoadFailed what={t('What will be in it')} why={why(failed)} retry={() => setN((x) => x + 1)} /> : !preview ? <Spinner /> : <Preview preview={preview} />}
      </Section>
      <Summary categories={categories} />
    </>
  )
}

function Preview({ preview }: { preview: BundlePreview }) {
  return (
    <>
      <ul className="lg-parts" tabIndex={0} aria-label={t('Files in the ZIP')}>
        {preview.parts.map((p) => (
          <li key={p.name}>
            <div className="lg-file-text"><b>{p.name}</b><span>{tx(p.description)}</span></div>
            <span className="lg-part-size">{fileSizeText(p.size)}</span>
          </li>
        ))}
      </ul>
      <p className="lg-total">{t('About {size} before compression.', { size: fileSizeText(preview.total) })}</p>
      {preview.leftOut > 0 && <Notice tone="warn">{tn('{count} log file doesn’t fit and is left out. Fewer days leave room for it.', '{count} log files don’t fit and are left out. Fewer days leave room for them.', preview.leftOut)}</Notice>}
      {preview.sanitized && (
        <div className="lg-counts">
          <div className="lg-long-name">{t('What’s replaced')}</div>
          {preview.replaced.length > 0
            ? <ul className="lg-count-list">{preview.replaced.map((r) => <li key={r.kind}>{replacedText(r)}</li>)}</ul>
            : <p className="lg-total">{t('Nothing that needed replacing.')}</p>}
        </div>
      )}
    </>
  )
}
