// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useState } from 'react'
import { t, tn, tx } from '../../../i18n'
import { IconDownload } from '../../../icons'
import { btnClass } from '../../../ui/Button'
import { Segmented } from '../../../ui/Choice'
import { Switch } from '../../../ui/Field'
import { downloadLogBundlePath, previewLogBundle, type BundlePreview } from '../../api/client.generated'
import { useSession } from '../../session'
import { Row, Section, Spinner } from '../../ui/parts'
import { fileSize, why } from '../../words'
import { href, scrollKeys } from './shared'

const DAYS = [1, 3, 7, 14]
const SAMPLE_LINES = 8

// What each kind of placeholder stands for, in the order it's most likely to matter.
const KINDS: [string, (n: number) => string][] = [
  ['path', (n) => tn('{count} file path', '{count} file paths', n)],
  ['folder', (n) => tn('{count} folder', '{count} folders', n)],
  ['title', (n) => tn('{count} title', '{count} titles', n)],
  ['library', (n) => tn('{count} library name', '{count} library names', n)],
  ['user', (n) => tn('{count} account name', '{count} account names', n)],
  ['ip', (n) => tn('{count} IP address', '{count} IP addresses', n)],
  ['host', (n) => tn('{count} computer or web name', '{count} computer and web names', n)],
  ['mac', (n) => tn('{count} network card address', '{count} network card addresses', n)],
  ['email', (n) => tn('{count} email address', '{count} email addresses', n)],
  ['login', (n) => tn('{count} login in a web address', '{count} logins in web addresses', n)],
  ['device', (n) => tn('{count} device name', '{count} device names', n)],
  ['name', (n) => tn('{count} piece of encoded text', '{count} pieces of encoded text', n)],
]

// The logs in one file for someone helping you, made on this server when it's downloaded.
export function Bundle() {
  const { http } = useSession()
  const [days, setDays] = useState(3)
  const [sanitize, setSanitize] = useState(true)
  const [preview, setPreview] = useState<BundlePreview | null>(null)
  const [problem, setProblem] = useState('')
  useEffect(() => {
    let gone = false
    setPreview(null); setProblem('')
    previewLogBundle(http, { days, sanitize }).then((p) => { if (!gone) setPreview(p) }).catch((e) => { if (!gone) setProblem(why(e)) })
    return () => { gone = true }
  }, [http, days, sanitize])
  const replaced = new Map(preview?.replaced.map((r) => [r.kind, r.count]))
  const counted = KINDS.filter(([k]) => replaced.get(k))
  return (
    <Section title={t('Download logs')} desc={t('One ZIP file for someone helping you: recent logs, crash reports and a summary of this server. It’s made on this server when you ask, and nothing is ever uploaded. You decide who sees it.')}>
      <div className="app-pad">
        <div className="lg-go">
          <span className="lg-go-toggle">
            <Switch checked={sanitize} onChange={setSanitize} label={t('Sanitize for sharing')} />
            <b aria-hidden="true">{t('Sanitize for sharing')}</b>
          </span>
          <a className={btnClass('primary')} href={href(downloadLogBundlePath({ days, sanitize }))} download={sanitize ? 'wittymediaserver-logs-sanitized.zip' : 'wittymediaserver-logs.zip'}><IconDownload />{t('Download logs as ZIP')}</a>
        </div>
        {sanitize
          ? <p className="lg-go-note" role="status">{t('Safe to pass on. Names, addresses, paths and titles are replaced with placeholders such as {example}. The same thing keeps the same number throughout the file, so what happened to it can still be followed.', { example: '[path-3]' })}</p>
          : <div className="warn-box lg-note" role="status"><b>{t('This copy isn’t sanitized')}</b><br />{t('It holds your folder and file names, what’s in your libraries, account names and network addresses. Keep it for yourself, or read through it before you pass it on. Passwords, tokens and API keys are still taken out.')}</div>}
        <div className="lg-what">
          <div>
            <b>{t('Taken out when sanitized')}</b>
            <ul>
              <li>{t('Passwords, tokens, API keys and logins (these go from every copy)')}</li>
              <li>{t('IP addresses, computer names, web addresses and network card addresses')}</li>
              <li>{t('Account names and email addresses')}</li>
              <li>{t('File paths, folders, library names and the titles of what you own')}</li>
            </ul>
          </div>
          <div>
            <b>{t('What stays')}</b>
            <ul>
              <li>{t('What went wrong, and when')}</li>
              <li>{t('Versions, codecs, status codes and timings')}</li>
              <li>{t('The server’s own routes and source lines')}</li>
              <li>{t('File types, such as {example}', { example: '.mkv' })}</li>
            </ul>
          </div>
        </div>
      </div>
      <Row label={t('How far back')}>
        <div className="lg-days">
          <Segmented label={t('How far back')} value={String(days)} onChange={(d) => setDays(Number(d))} options={DAYS.map((d) => ({ value: String(d), label: tn('{count} day', '{count} days', d) }))} />
        </div>
      </Row>
      <div className="app-pad">
        <h3>{t('What will be in it')}</h3>
        {problem ? <div className="error" role="alert">{problem}</div>
          : !preview ? <Spinner />
          : (
            <>
              <ul className="lg-parts" tabIndex={0} aria-label={t('Files in the ZIP')} onKeyDown={scrollKeys}>
                {preview.parts.map((p) => (
                  <li key={p.name}>
                    <div className="lg-file-text"><b>{p.name}</b><span>{tx(p.description)}</span></div>
                    <span className="lg-part-size">{fileSize(p.size)}</span>
                  </li>
                ))}
              </ul>
              <p className="lg-total" role="status">{t('About {size} before compression.', { size: fileSize(preview.total) })}</p>
              {preview.leftOut > 0 && <p className="lg-total">{tn('The oldest log file is left out, to keep the ZIP small.', 'The oldest {count} log files are left out, to keep the ZIP small.', preview.leftOut)}</p>}
              {preview.sanitized && preview.scanned > 0 && (
                <div className="lg-counts">
                  <div className="lg-long-name">{tn('What’s replaced, in the newest line and the summary', 'What’s replaced, in the newest {count} lines and the summary', preview.scanned)}</div>
                  {counted.length > 0
                    ? <ul className="lg-count-list">{counted.map(([k, words]) => <li key={k}>{words(replaced.get(k)!)}</li>)}</ul>
                    : <p className="lg-total">{t('Nothing that needed replacing.')}</p>}
                </div>
              )}
              {preview.changed.length > 0 && (
                <details className="lg-changed">
                  <summary>{t('Compare some lines, before and after')}</summary>
                  <p className="lg-total">{t('“Before” is only on this page, and stays on this server. It isn’t in the ZIP.')}</p>
                  {preview.changed.map((c, i) => (
                    <div key={i} className="lg-changed-one">
                      <div className="lg-long-name">{t('Before')}</div>
                      <pre className="lg-pre" tabIndex={0} aria-label={t('Line {n} before', { n: i + 1 })} onKeyDown={scrollKeys}>{c.before}</pre>
                      <div className="lg-long-name">{t('After')}</div>
                      <pre className="lg-pre" tabIndex={0} aria-label={t('Line {n} after', { n: i + 1 })} onKeyDown={scrollKeys}>{c.after}</pre>
                    </div>
                  ))}
                </details>
              )}
              {preview.sample.length > 0 && (
                <>
                  <div className="lg-long-name">{t('A few lines as they will appear')}</div>
                  <pre className="lg-pre" tabIndex={0} aria-label={t('Sample lines')} onKeyDown={scrollKeys}>{preview.sample.slice(0, SAMPLE_LINES).join('\n')}</pre>
                </>
              )}
            </>
          )}
      </div>
    </Section>
  )
}
