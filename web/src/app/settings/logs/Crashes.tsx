// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useEffect, useState } from 'react'
import { useSearchParams } from 'react-router-dom'
import { t, tk, tn, tx } from '../../../i18n'
import { IconCheck, IconDownload, IconTrash } from '../../../icons'
import { Button, LinkButton, btnClass } from '../../../ui/Button'
import { EmptyState } from '../../../ui/EmptyState'
import { ask } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import { deleteCrash, downloadCrashPartPath, getCrash, getCrashPath, type Crash } from '../../api/client.generated'
import { useSession } from '../../session'
import { Section } from '../../ui/parts'
import { fileSize, why } from '../../words'
import { href, scrollKeys, when } from './shared'

const KIND_WORDS: Record<string, string> = {
  panic: tk('Caught; the server carried on'),
  'unclean stop': tk('Stopped without shutting down'),
  saved: tk('Saved from Settings'),
}

// What can be kept beside a report, for whoever looks into it.
const PART_WORDS: Record<string, string> = { flight: tk('The last 10 minutes'), trace: tk('Execution trace') }

const bannerTitle = (c: Crash) => c.kind === 'panic' ? t('Part of the server crashed on {when}', { when: when(c.time) })
  : t('The server stopped unexpectedly on {when}', { when: when(c.time) })

function Save({ id, variant }: { id: string; variant?: 'ghost' }) {
  return <a className={btnClass(variant, 'sm')} href={href(getCrashPath(id, { download: true }))} download={id + '.txt'} aria-label={t('Download {name}', { name: id + '.txt' })}><IconDownload />{t('Download')}</a>
}

// What the top of the page says about reports not yet looked at.
export function CrashBanner({ crashes, onSeen }: { crashes: Crash[]; onSeen: (id: string) => void }) {
  const unseen = crashes.filter((c) => !c.seen && c.kind !== 'saved')
  if (!unseen.length) return null
  const c = unseen[0]
  return (
    <div className="lg-banner bad" role="alert">
      <div className="lg-banner-text">
        <b>{bannerTitle(c)}</b>
        {c.summary && <p>{tx(c.summary)}</p>}
        {unseen.length > 1 && <p>{tn('There is {count} more report you haven’t looked at.', 'There are {count} more reports you haven’t looked at.', unseen.length - 1)}</p>}
      </div>
      <div className="lg-banner-actions">
        <LinkButton size="sm" to={`?tab=crashes&crash=${encodeURIComponent(c.id)}`}>{t('View')}</LinkButton>
        <Save id={c.id} />
        <Button size="sm" variant="ghost" icon={<IconCheck />} onClick={() => onSeen(c.id)}>{t('Mark as seen')}</Button>
        <LinkButton size="sm" variant="ghost" to="?tab=bundle">{t('Download all logs')}</LinkButton>
      </div>
    </div>
  )
}

function Report({ crash, onSeen }: { crash: Crash; onSeen: (id: string) => void }) {
  const { http } = useSession()
  const [text, setText] = useState<string | null>(null)
  const [problem, setProblem] = useState('')
  useEffect(() => {
    let gone = false
    getCrash(http, crash.id).then((r) => r.text()).then((body) => {
      if (gone) return
      setText(body)
      if (!crash.seen) onSeen(crash.id) // it's been looked at now
    }).catch((e) => { if (!gone) setProblem(why(e)) })
    return () => { gone = true }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [http, crash.id])
  if (problem) return <div className="error lg-note" role="alert">{problem}</div>
  if (text === null) return <p className="muted lg-note" role="status">{t('Reading the report…')}</p>
  return <pre className="lg-pre tall" tabIndex={0} aria-label={t('Crash report')} onKeyDown={scrollKeys}>{text}</pre>
}

export function Crashes({ crashes, reload, onSeen }: { crashes: Crash[]; reload: () => void; onSeen: (id: string) => void }) {
  const { http } = useSession()
  const [params, setParams] = useSearchParams()
  const open = params.get('crash') || ''
  const show = (id: string) => setParams((p) => {
    const n = new URLSearchParams(p)
    if (id) n.set('crash', id); else n.delete('crash')
    return n
  }, { replace: true })
  const remove = async (c: Crash) => {
    if (!await ask({ title: t('Delete this crash report?'), body: t('The report from {when} will be gone for good. Download it first if someone may need it.', { when: when(c.time) }), confirm: t('Delete'), cancel: t('Keep it'), danger: true })) return
    try {
      await deleteCrash(http, c.id)
      if (open === c.id) show('')
      reload()
      toast(t('Crash report deleted'))
    } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  return (
    <Section title={t('Crash reports')} desc={t('Written when the server crashes, stops without shutting down or stops answering, and when you save what just happened. They stay on this server; the newest keep the detail beside them. Passwords and tokens are left out.')}>
      <div className="app-pad">
        {crashes.length === 0
          ? <EmptyState icon={<IconCheck />} title={t('No crashes')} text={t('Nothing has gone wrong that needed a report.')} />
          : (
            <ul className="lg-crashes">
              {crashes.map((c) => (
                <li key={c.id}>
                  <div className="lg-crash-top">
                    <div className="lg-file-text">
                      <b>{tx(KIND_WORDS[c.kind]) || c.kind}{!c.seen && <span className="set-badge lg-new">{t('New')}</span>}</b>
                      <span>{when(c.time)}{c.version ? ' · ' + t('version {version}', { version: c.version }) : ''} · {fileSize(c.size)}</span>
                    </div>
                  </div>
                  {c.summary && <p className="lg-crash-summary">{tx(c.summary)}</p>}
                  <div className="lg-actions">
                    <Button size="sm" aria-expanded={open === c.id} onClick={() => show(open === c.id ? '' : c.id)}>{open === c.id ? t('Hide') : t('View')}</Button>
                    <Save id={c.id} />
                    {c.parts.map((p) => <a key={p} className={btnClass('default', 'sm')} href={href(downloadCrashPartPath(c.id, p))} download={`${c.id}.${p}`}><IconDownload />{tx(PART_WORDS[p]) || p}</a>)}
                    <Button size="sm" variant="ghost" icon={<IconTrash />} onClick={() => void remove(c)}>{t('Delete')}</Button>
                  </div>
                  {open === c.id && <Report crash={c} onSeen={onSeen} />}
                </li>
              ))}
            </ul>
          )}
      </div>
    </Section>
  )
}
