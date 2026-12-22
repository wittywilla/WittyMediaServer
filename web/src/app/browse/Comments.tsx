// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What people wrote about a video. Imported comments are only read; adults and administrators write (the server checks).

import { useCallback, useEffect, useState, type FormEvent } from 'react'
import { t, tn, date } from '../../i18n'
import { Button } from '../../ui/Button'
import { Textarea } from '../../ui/Field'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { addComment, deleteComment, editComment, listComments, type Comment } from '../api/client.generated'
import { useMe, useSession } from '../session'
import { why } from '../words'
import { mayCreate } from './model'

export function Comments({ id }: { id: string }) {
  const { http } = useSession()
  const me = useMe()
  const [list, setList] = useState<Comment[] | null>(null)
  const [total, setTotal] = useState(0)
  const [body, setBody] = useState('')
  const [to, setTo] = useState<{ reply?: Comment; edit?: Comment }>({})
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState('')
  const load = useCallback((offset: number) => {
    listComments(http, id, { offset }).then((p) => {
      setList((was) => (offset && was ? [...was, ...p.comments] : p.comments))
      setTotal(p.total)
    }, (e) => setFailure(why(e)))
  }, [http, id])
  useEffect(() => { setList(null); setTo({}); setBody(''); setFailure(''); load(0) }, [load])
  const may = mayCreate(me)

  const send = async (e: FormEvent) => {
    e.preventDefault()
    if (!body.trim() || busy) return
    setBusy(true); setFailure('')
    try {
      if (to.edit) await editComment(http, to.edit.id, { body: body.trim() })
      else await addComment(http, id, { body: body.trim(), ...(to.reply ? { parentId: to.reply.id } : {}) })
      setBody(''); setTo({}); load(0)
    } catch (x) { setFailure(why(x)) }
    setBusy(false)
  }
  const remove = async (c: Comment) => {
    if (!await ask({ title: t('Delete this comment?'), body: t('It is gone for good.'), confirm: t('Delete'), danger: true })) return
    try { await deleteComment(http, c.id); load(0) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }

  const all = list ?? []
  const row = (c: Comment) => {
    const replies = all.filter((x) => x.parentId === c.id)
    return (
      <li key={c.id}>
        <div><b><bdi>{c.author || t('Someone')}</bdi></b> <span className="muted">{date(c.createdAt)}{c.editedAt ? ' · ' + t('edited') : ''}{c.imported ? ' · ' + t('from the archive') : ''}{c.likes ? ' · ♥ ' + c.likes : ''}</span></div>
        <p dir="auto">{c.body}</p>
        {!c.imported && <div className="br-tools">
          {may && <Button size="sm" variant="ghost" onClick={() => setTo({ reply: c })}>{t('Reply')}</Button>}
          {may && c.mine && <Button size="sm" variant="ghost" onClick={() => { setTo({ edit: c }); setBody(c.body) }}>{t('Edit')}</Button>}
          {(c.mine || me?.role === 'admin') && <Button size="sm" variant="ghost" onClick={() => void remove(c)}>{t('Delete')}</Button>}
        </div>}
        {replies.length > 0 && <ul>{replies.map(row)}</ul>}
      </li>
    )
  }
  return (
    <section className="br-comments" aria-label={t('Comments')}>
      <h2>{tn('{count} comment', '{count} comments', total)}</h2>
      {may && <form onSubmit={(e) => void send(e)}>
        {(to.reply || to.edit) && <p className="muted">{to.reply ? t('Replying to {name}', { name: to.reply.author }) : t('Edit your comment')} <Button size="sm" variant="ghost" onClick={() => { setTo({}); setBody('') }}>{t('Cancel')}</Button></p>}
        <Textarea aria-label={t('Your comment')} rows={2} maxLength={2000} value={body} onChange={(e) => setBody(e.target.value)} />
        <Button type="submit" size="sm" variant="primary" busy={busy} disabled={!body.trim()}>{to.edit ? t('Save') : t('Comment')}</Button>
      </form>}
      {failure && <div className="error" role="alert">{failure}</div>}
      {list && !list.length && <p className="muted">{t('No comments yet.')}</p>}
      <ul>{all.filter((c) => !c.parentId || !all.some((x) => x.id === c.parentId)).map(row)}</ul>
      {list && list.length < total && <Button size="sm" onClick={() => load(list.length)}>{t('Show more')}</Button>}
    </section>
  )
}
