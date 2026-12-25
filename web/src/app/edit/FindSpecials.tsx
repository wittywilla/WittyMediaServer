// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Finding special features on the free sources an administrator turned on, and downloading the free ones. Nothing is
// searched or downloaded until asked.

import { useState } from 'react'
import { t } from '../../i18n'
import { fileSizeText } from '../../sizeText'
import { Button } from '../../ui/Button'
import { Switch } from '../../ui/Field'
import { toast } from '../../ui/Toast'
import { changeSettings, downloadSpecial, findSpecials, getSettings, listSpecialDownloads, type SpecialFinds, type SpecialHit } from '../api/client.generated'
import { BASE } from '../api/http.ts'
import { useReload } from '../forms'
import { useSession } from '../session'
import { LoadFailed, Section, Spinner } from '../ui/parts'
import { why } from '../words'
import { Downloads } from './Downloads'

const SOURCES = [
  { setting: 'specialsArchive', source: 'internet-archive', name: 'Internet Archive' },
  { setting: 'specialsCommons', source: 'wikimedia-commons', name: 'Wikimedia Commons' },
]
const sourceName = (source: string) => SOURCES.find((s) => s.source === source)?.name ?? source

// What the license lets a person do, in plain words.
const licenseWords = (license: string) => {
  switch (license) {
    case 'public-domain': return t('Public domain: free for anyone to use')
    case 'cc-by': return t('Creative Commons: free to use with credit')
    case 'cc-by-sa': return t('Creative Commons: free with credit, shared the same way')
    case 'cc-by-nd': return t('Creative Commons: free with credit, unchanged')
    case 'cc-by-nc': return t('Creative Commons: free with credit, not for money')
    case 'cc-by-nc-sa': return t('Creative Commons: free with credit, not for money, shared the same way')
    case 'cc-by-nc-nd': return t('Creative Commons: free with credit, not for money, unchanged')
    case 'none': return t('No license is stated')
    default: return t('Its license isn’t one known to be free')
  }
}

export function FindSpecials({ itemId, kindName, done }: { itemId: string; kindName: (kind: string) => string; done: () => void }) {
  const { http } = useSession()
  const settings = useReload(() => getSettings(http))
  const [busy, setBusy] = useState(false)
  const [found, setFound] = useState<SpecialFinds | null>(null)
  const queue = useReload(() => listSpecialDownloads(http))
  const download = async (hit: SpecialHit) => {
    try {
      await downloadSpecial(http, itemId, { source: hit.source, ref: hit.ref, file: hit.file ?? '' })
      toast(t('Added to the downloads'))
    } catch (e) {
      toast(why(e), { tone: 'danger' })
    } finally {
      queue.reload()
    }
  }
  const queued = (hit: SpecialHit) => !!queue.value?.downloads.some((d) => d.onId === itemId && d.source === hit.source && d.ref === hit.ref)
  const on = (setting: string) => settings.value?.values[setting] === true
  const turn = async (setting: string, value: boolean) => {
    try {
      await changeSettings(http, { values: { [setting]: value } })
      setFound(null)
    } catch (e) {
      toast(why(e), { tone: 'danger' })
    } finally {
      settings.reload()
    }
  }
  const find = async () => {
    setBusy(true)
    setFound(null)
    try {
      setFound(await findSpecials(http, itemId))
    } catch (e) {
      toast(why(e), { tone: 'danger' })
    } finally {
      setBusy(false)
    }
  }
  return (
    <>
    <Section id="specials-find" title={t('Find special features')}>
      <p>{t('Only the title you search for is sent, and only to the places you turn on. Nothing is downloaded unless you ask, or turn on getting them by itself for a library.')}</p>
      {!settings.value ? (settings.failed ? <LoadFailed what={t('Find special features')} why={why(settings.failed)} retry={settings.reload} /> : <Spinner />) : (
        <>
          <ul className="sp-sources">
            {SOURCES.map((s) => (
              <li key={s.setting}>
                <bdi>{s.name}</bdi>
                <Switch label={s.name} checked={on(s.setting)} onChange={(v) => void turn(s.setting, v)} />
              </li>
            ))}
          </ul>
          <div className="sp-actions">
            <Button variant="primary" busy={busy} disabled={!SOURCES.some((s) => on(s.setting))} onClick={() => void find()}>{t('Find special features')}</Button>
          </div>
        </>
      )}
      <div role="status">
        {busy && <p className="muted">{t('Searching. This can take a little while.')}</p>}
        {found && <p className="muted">{t('Searched for: {title}', { title: found.searched })}</p>}
        {found?.failed.map((source) => <p key={source}>{t('{source} didn’t answer.', { source: sourceName(source) })}</p>)}
        {!!found?.failed.length && <Button onClick={() => void find()}>{t('Try again')}</Button>}
        {found && !found.hits.length && <p className="muted">{t('Nothing found.')}</p>}
        {found?.hits.some((h) => !h.sure) && <p>{t('Check that each one is this title, unless it says it is a sure match.')}</p>}
      </div>
      {!!found?.hits.length && <ul className="sp-rows">{found.hits.map((h) => <HitRow key={h.source + ' ' + h.ref} hit={h} kind={kindName(h.extraType)} queued={queued(h)} download={download} />)}</ul>}
    </Section>
    <Downloads queue={queue.value} reload={queue.reload} done={done} />
    </>
  )
}

function HitRow({ hit, kind, queued, download }: { hit: SpecialHit; kind: string; queued: boolean; download: (hit: SpecialHit) => Promise<void> }) {
  const [asking, setAsking] = useState(false)
  const facts = [
    kind,
    hit.runtimeMs ? t('{count} min', { count: Math.max(1, Math.round(hit.runtimeMs / 60000)) }) : '',
    hit.sizeBytes ? fileSizeText(hit.sizeBytes) : '',
    sourceName(hit.source),
  ]
  return (
    <li className="sp-hit">
      {hit.hasPicture && <img src={`${BASE}/specials/find/picture?${new URLSearchParams({ source: hit.source, ref: hit.ref })}`} alt="" loading="lazy" onError={(e) => { e.currentTarget.hidden = true }} />}
      <div className="sp-what">
        <b><bdi>{hit.title}</bdi></b>
        <span className="muted">{facts.filter(Boolean).join(' · ')}</span>
        {hit.sure && <span>{t('Sure match')}</span>}
        <span>{licenseWords(hit.license)}</span>
        <span><b>{hit.downloadable ? t('Free to download') : t('Link only')}</b></span>
        {hit.downloadable && (
          <div className="sp-get">
            <Button busy={asking} disabled={queued} aria-label={t('{action}: {title}', { action: queued ? t('In the downloads') : t('Download'), title: hit.title })}
              onClick={() => { setAsking(true); void download(hit).finally(() => setAsking(false)) }}>
              {queued ? t('In the downloads') : t('Download')}
            </Button>
          </div>
        )}
        <a className="sp-link" href={hit.pageUrl} target="_blank" rel="noopener noreferrer" aria-label={t('{action}: {title}', { action: t('Open on {source}', { source: sourceName(hit.source) }), title: hit.title })}>{t('Open on {source}', { source: sourceName(hit.source) })}</a>
      </div>
    </li>
  )
}
