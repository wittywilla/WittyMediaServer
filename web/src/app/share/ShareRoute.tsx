// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Sharing a title: the address for people with an account here, and a link for someone without one, with its own end.
// At /share/:items, one title or several together (then ?title= is what the set is called).
import { useState, type FormEvent } from 'react'
import { useNavigate, useParams, useSearchParams } from 'react-router-dom'
import { t } from '../../i18n'
import { Button, LinkButton } from '../../ui/Button'
import { Field, Input, Select } from '../../ui/Field'
import { toast } from '../../ui/Toast'
import { createShare, getItem, getRemoteStatus, LIMITS } from '../api/client.generated'
import { useFormState, useReload } from '../forms'
import { copyText } from '../screens/files'
import { CopyByHand } from '../screens/CopyByHand'
import { useMe, useSession } from '../session'
import { LoadFailed, NotFound, PageHead, Section, Spinner, Tick } from '../ui/parts'
import { why } from '../words'
import { DAYS, homeOnly, idsIn, linkOf } from './links'
import { serverOrigin } from '../api/http.ts'
import './share.css'

const dayWords = (days: number) => days === 0 ? t('No end date') : days === 1 ? t('1 day') : days === 7 ? t('7 days') : days === 30 ? t('30 days') : t('1 year')

export default function ShareRoute() {
  const { items } = useParams()
  const ids = idsIn(items)
  return ids.length ? <Share key={ids.join()} ids={ids} /> : <NotFound />
}

function Share({ ids }: { ids: string[] }) {
  const { http } = useSession()
  const me = useMe()
  const navigate = useNavigate()
  const [search] = useSearchParams()
  const set = ids.length > 1 || search.has('title')
  const { value: first, failed, reload } = useReload(() => getItem(http, ids[0]))
  const [name, setName] = useState(search.get('title') ?? '')
  const [days, setDays] = useState<number>(30)
  const [download, setDownload] = useState(false)
  const [link, setLink] = useState('')
  const [byHand, setByHand] = useState('')
  const f = useFormState<'title'>()
  // The address the server is reached by from outside, where it has one: a link made at home would only work at home.
  const remote = useReload(() => getRemoteStatus(http))
  const stuck = !remote.value?.publicUrl && !!(remote.value || remote.failed) && homeOnly(new URL(serverOrigin()).hostname)
  const maker = me.role === 'admin' || me.role === 'adult'

  const copy = async (text: string) => { if (await copyText(text)) toast(t('Link copied')); else setByHand(text) }
  const make = (e: FormEvent) => {
    e.preventDefault()
    if (f.busy || !f.check(set && !name.trim() ? { title: t('Give it a name.') } : {})) return
    void f.send(['title'], async () => {
      const made = await createShare(http, { kind: set ? 'photos' : 'item', itemIds: ids, ...(set ? { title: name.trim() } : {}), days, allowDownload: download })
      const outside = await getRemoteStatus(http).then((r) => r.publicUrl.replace(/\/+$/, ''), () => '')
      setLink(linkOf(outside || serverOrigin(), made.secret))
    })
  }

  if (failed && !first) return <LoadFailed what={t('Share')} why={why(failed)} retry={reload} />
  if (!first) return <Spinner />
  const title = set ? name.trim() || first.title : first.title
  const pictures = set || first.kind === 'photo'
  return (
    <>
      <PageHead title={t('Share “{title}”', { title })} actions={<Button onClick={() => navigate(-1)}>{t('Done')}</Button>} />
      {!maker ? <Section><p>{t('Ask an adult to make a link.')}</p></Section>
        : link ? (
          <Section title={t('With someone without an account')} desc={t('This is the only time the link is shown: the server keeps just a fingerprint of it. You can end it any time in Settings, Sharing.')}>
            <div className="ui-dialog-form">
              <Field label={t('Link to share')}><Input className="share-link" readOnly value={link} onFocus={(e) => e.currentTarget.select()} /></Field>
              <div className="actions"><Button variant="ghost" onClick={() => setLink('')}>{t('Make another')}</Button><Button variant="primary" onClick={() => void copy(link)}>{t('Copy')}</Button></div>
            </div>
          </Section>
        ) : (
          <Section title={t('With someone without an account')} desc={pictures ? t('They see only this, without signing in. Pictures are made again by the server, so camera details and locations stay here.') : t('They can watch only this, without signing in.')}>
            <form ref={f.form} className="ui-dialog-form" noValidate onSubmit={make}>
              {set && <Field label={t('Name')} required error={f.problems.title}><Input value={name} maxLength={LIMITS.NewShare.title.maxLength} onChange={(e) => setName(e.target.value)} /></Field>}
              <Field label={t('Ends after')}>
                <Select value={String(days)} onChange={(e) => setDays(Number(e.target.value))} options={DAYS.map((d) => ({ value: String(d), label: dayWords(d) }))} />
              </Field>
              <Tick checked={download} onChange={setDownload} title={t('Allow downloading the original files')} text={pictures ? t('The full-size picture, with what the camera noted beside it left out, such as where it was taken.') : t('Lets them save a copy of the file.')} />
              {f.failure && <div className="error" role="alert">{f.failure}</div>}
              {stuck && (
                <div role="status">
                  <p>{t('This link only works on your home Wi-Fi. To share further, turn on Away from home.')}</p>
                  {me.role === 'admin' ? <LinkButton size="sm" to="/settings/remote">{t('Set up Away from home')}</LinkButton> : <p className="muted">{t('Ask whoever runs this server to turn it on.')}</p>}
                </div>
              )}
              <div className="actions"><Button type="submit" variant="primary" busy={f.busy}>{t('Make a link')}</Button></div>
            </form>
          </Section>
        )}
      {byHand && <CopyByHand text={byHand} onClose={() => setByHand('')} />}
    </>
  )
}
