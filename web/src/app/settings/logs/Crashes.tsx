// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useState } from 'react'
import { useSearchParams } from 'react-router-dom'
import { t } from '../../../i18n'
import { IconCheck, IconTrash } from '../../../icons'
import { fileSizeText } from '../../../sizeText'
import { Button } from '../../../ui/Button'
import { EmptyState } from '../../../ui/EmptyState'
import { ask } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import { deleteCrash, downloadCrashPartPath, getCrashPath, type Crash } from '../../api/client.generated'
import { BASE } from '../../api/http'
import { saveFile } from '../../screens/files'
import { useSession } from '../../session'
import { LoadFailed, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import { moment } from './words'

const kindName = (kind: string): string => {
  switch (kind) {
    case 'panic': return t('Caught; the server carried on')
    case 'unclean stop': return t('Stopped without shutting down')
    case 'saved': return t('Saved from Settings')
    default: return kind
  }
}
const partName = (part: string): string => {
  switch (part) {
    case 'flight': return t('The last minutes')
    case 'trace': return t('What the program was doing')
    default: return part
  }
}

// The reports, newest first. Which one is open is in the address, so the banner and a link can open it.
export function Crashes({ crashes, seen, reload }: { crashes: Crash[]; seen: (id: string) => void; reload: () => void }) {
  const { http } = useSession()
  const [params, setParams] = useSearchParams()
  const open = params.get('crash') ?? ''
  const show = (id: string) => setParams((was) => { const next = new URLSearchParams(was); if (id) next.set('crash', id); else next.delete('crash'); return next }, { replace: true })
  const remove = async (c: Crash) => {
    if (!await ask({ title: t('Delete this report?'), body: t('The report from {when} will be gone for good. Download it first if someone may need it.', { when: moment(c.time) }), confirm: t('Delete'), danger: true })) return
    try {
      await deleteCrash(http, c.id)
      if (open === c.id) show('')
      reload()
      toast(t('Report deleted'))
    } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  return (
    <Section title={t('Crash reports')} desc={t('Written when part of the server crashes, when it stopped without shutting down, and when you save what just happened. Passwords and tokens are left out.')}>
      {crashes.length === 0 ? <EmptyState icon={<IconCheck />} title={t('No crashes')} text={t('Nothing has gone wrong that needed a report.')} /> : (
        <ul className="lg-crashes">
          {crashes.map((c) => {
            const when = moment(c.time)
            return (
              <li key={c.id}>
                <div className="lg-file-text">
                  <b>{kindName(c.kind)}{!c.seen && <span className="set-badge lg-new">{t('New')}</span>}</b>
                  <span>{when}{c.version && <> · {t('version {version}', { version: c.version })}</>} · {fileSizeText(c.size)}</span>
                </div>
                {c.summary && <p className="lg-crash-summary"><bdi>{c.summary}</bdi></p>}
                <div className="lg-actions">
                  <Button size="sm" aria-expanded={open === c.id} aria-label={open === c.id ? t('Hide the report from {when}', { when }) : t('View the report from {when}', { when })} onClick={() => show(open === c.id ? '' : c.id)}>{open === c.id ? t('Hide') : t('View')}</Button>
                  {!c.seen && <Button size="sm" onClick={() => seen(c.id)}>{t('Mark as seen')}</Button>}
                  <Button size="sm" aria-label={t('Download the report from {when}', { when })} onClick={() => saveFile(BASE + getCrashPath(c.id, { download: true }))}>{t('Download')}</Button>
                  {c.parts.map((p) => <Button key={p} size="sm" aria-label={t('Download: {part}', { part: partName(p) })} onClick={() => saveFile(BASE + downloadCrashPartPath(c.id, p))}>{partName(p)}</Button>)}
                  <Button size="sm" variant="ghost" icon={<IconTrash />} aria-label={t('Delete the report from {when}', { when })} onClick={() => void remove(c)}>{t('Delete')}</Button>
                </div>
                {open === c.id && <Report crash={c} seen={seen} />}
              </li>
            )
          })}
        </ul>
      )}
    </Section>
  )
}

function Report({ crash, seen }: { crash: Crash; seen: (id: string) => void }) {
  const { http } = useSession()
  const [text, setText] = useState<string | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const [n, setN] = useState(0)
  useEffect(() => {
    let on = true
    setFailed(null)
    http.raw('GET', getCrashPath(crash.id)).then((r) => r.text()).then((x) => { if (on) setText(x) }, (e) => { if (on) setFailed(e) })
    return () => { on = false }
  }, [http, crash.id, n])
  // Read is seen.
  const fresh = text !== null && !crash.seen
  useEffect(() => { if (fresh) seen(crash.id) }, [fresh, crash.id, seen])
  if (failed) return <LoadFailed what={t('The report')} why={why(failed)} retry={() => setN((x) => x + 1)} />
  if (text === null) return <Spinner />
  return <pre className="lg-pre tall" dir="ltr" tabIndex={0} role="region" aria-label={t('Crash report')}>{text}</pre>
}
