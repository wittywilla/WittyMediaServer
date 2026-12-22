// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Sharing a title (WEB-650): a link inside this server for people with a profile, and, for a picture or video, a link
// for someone with no account, with an end date. Its secret is shown once. The links already made for this title are
// listed here once the server can tell them apart (titleShares.ts); all of them are under Settings, Share links.

import { useEffect, useRef, useState } from 'react'
import { Link } from 'react-router-dom'
import { date, t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Field, Input, Select } from '../../ui/Field'
import { ask, Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { createShare, endShare, getAppChoices, getItem, getMyLimits, type ShareMade } from '../api/client.generated'
import { useReload } from '../forms'
import { useMe, useSession } from '../session'
import { Spinner, Tick } from '../ui/parts'
import { why } from '../words'
import { mayShare, prefixedShow } from './rules.ts'
import { Note } from './Note'
import { titleShares, type TitleShares } from './titleShares'

export function ShareDialog({ itemId, close }: { itemId: string; close: () => void }) {
  const { http } = useSession()
  const me = useMe()
  const show = prefixedShow(itemId)
  const { value, failed } = useReload(async () => {
    const item = await getItem(http, show ?? itemId)
    // Not knowing whether it may be shared is the same as may not.
    const may = await Promise.all([getAppChoices(http), getMyLimits(http)]).then(([c, l]) => mayShare(me, c.shareLinks, l), () => false)
    return { item, may }
  })
  const [days, setDays] = useState('30')
  const [download, setDownload] = useState(false)
  const [made, setMade] = useState<ShareMade | null>(null)
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState('')
  const inside = useRef<HTMLInputElement>(null)
  const outside = useRef<HTMLInputElement>(null)
  if (!value) {
    return <Dialog title={t('Share')} onClose={close}>{failed ? <p className="error" role="alert">{why(failed)}</p> : <Spinner />}</Dialog>
  }
  const { item, may } = value
  const link = window.location.origin + (item.kind === 'show' ? '/show/' : '/item/') + encodeURIComponent(item.id)
  const file = ['movie', 'episode', 'video'].includes(item.kind)
  const copy = async (text: string, field: HTMLInputElement | null) => {
    try { await navigator.clipboard.writeText(text); toast(t('Link copied')) } catch { field?.select(); toast(t('Press Copy on your keyboard to copy the link.'), { tone: 'warn' }) }
  }
  const make = async () => {
    setBusy(true); setErr('')
    try { setMade(await createShare(http, { kind: 'item', itemIds: [item.id], days: Number(days), allowDownload: download })) } catch (e) { setErr(why(e)) } finally { setBusy(false) }
  }
  const end = async () => {
    if (!made || !await ask({ title: t('End the link to “{title}”?', { title: item.title }), body: t('Anyone who has it will no longer be able to open it. This can’t be undone.'), confirm: t('End link'), danger: true })) return
    try { await endShare(http, made.share.id); setMade(null); toast(t('Link ended')) } catch (e) { setErr(why(e)) }
  }
  const secretLink = made ? window.location.origin + '/s/' + encodeURIComponent(made.secret) : ''
  return (
    <Dialog title={t('Share “{title}”', { title: item.title })} onClose={close} actions={<Button variant="primary" onClick={close}>{t('Done')}</Button>}>
      <div className="te-stack">
        <Field label={t('For people with a profile here')}>
          <div className="te-row">
            <Input ref={inside} readOnly aria-label={t('Link for people with a profile here')} value={link} onFocus={(e) => e.currentTarget.select()} />
            <Button size="sm" onClick={() => void copy(link, inside.current)}>{t('Copy link')}</Button>
          </div>
        </Field>
        {may && file && (
          <section className="te-section" aria-label={t('For someone without an account')}>
            <h3>{t('For someone without an account')}</h3>
            {made ? <>
              <div className="te-row">
                <Input ref={outside} readOnly aria-label={t('Link for someone without an account')} value={secretLink} onFocus={(e) => e.currentTarget.select()} />
                <Button size="sm" onClick={() => void copy(secretLink, outside.current)}>{t('Copy link')}</Button>
              </div>
              <p role="status" className="muted">{t('Copy it now: it can’t be shown again.')}</p>
              <div className="te-row"><Button size="sm" variant="ghost" onClick={() => void end()}>{t('End link')}</Button></div>
            </> : <>
              <Field label={t('How long it lasts')}>
                <Select value={days} onChange={(e) => setDays(e.target.value)} options={[
                  { value: '1', label: t('1 day') }, { value: '7', label: t('7 days') }, { value: '30', label: t('30 days') }, { value: '365', label: t('1 year') }, { value: '0', label: t('No end date') },
                ]} />
              </Field>
              <Tick checked={download} onChange={setDownload} title={t('Allow downloading the original file')} />
              <div className="te-row"><Button variant="primary" busy={busy} onClick={() => void make()}>{t('Make link')}</Button></div>
              <Note kind="sharing" />
            </>}
          </section>
        )}
        {may && titleShares && <Made list={titleShares} itemId={item.id} title={item.title} newest={made?.share.id} />}
        {err && <p className="error" role="alert">{err}</p>}
        {may && <p><Link to="/settings/sharing" onClick={close}>{t('See and end your links')}</Link></p>}
      </div>
    </Dialog>
  )
}

// The links this account already made for the title. Their secrets can't be shown again; each can be ended.
function Made({ list, itemId, title, newest }: { list: TitleShares; itemId: string; title: string; newest?: string }) {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => list(http, itemId))
  // A link just made or ended is read again.
  useEffect(() => { reload() }, [newest])
  const end = async (id: string) => {
    if (!await ask({ title: t('End the link to “{title}”?', { title }), body: t('Anyone who has it will no longer be able to open it. This can’t be undone.'), confirm: t('End link'), danger: true })) return
    try { await endShare(http, id); toast(t('Link ended')); reload() } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  if (failed && !value) return <p className="error" role="alert">{why(failed)}</p>
  if (!value?.shares.length) return null
  return (
    <section className="te-section" aria-label={t('Links already made')}>
      <h3>{t('Links already made')}</h3>
      <ul>{value.shares.map((s) => {
        const when = date(Date.parse(s.createdAt), { dateStyle: 'medium' })
        return (
          <li key={s.id} className="te-row">
            <span>{when}{s.expiresAt && <> · {t('Ends {date}', { date: date(Date.parse(s.expiresAt), { dateStyle: 'medium' }) })}</>}</span>
            <Button size="sm" variant="ghost" aria-label={t('End the link made {date}', { date: when })} onClick={() => void end(s.id)}>{t('End link')}</Button>
          </li>
        )
      })}</ul>
    </section>
  )
}
