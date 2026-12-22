// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The links people made for someone without an account: whether they may, and which there are.
import { useState } from 'react'
import { date, t, tn } from '../../i18n'
import { Button } from '../../ui/Button'
import { Switch } from '../../ui/Field'
import { ask } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import { changeSettings, endShare, getAppChoices, listShares, type Share } from '../api/client.generated'
import { useChanges } from '../events'
import { useReload } from '../forms'
import { useMe, useSession } from '../session'
import { LoadFailed, PageHead, Row, Section, Spinner, Tick } from '../ui/parts'
import { why } from '../words'

export function Sharing() {
  const me = useMe()
  return (
    <>
      <PageHead title={t('Share links')} desc={t('What can be seen by someone without an account.')} />
      {me.role === 'admin' && <Allowed />}
      <Links />
    </>
  )
}

function Allowed() {
  const { http } = useSession()
  const { value, failed, reload, set } = useReload(() => getAppChoices(http))
  useChanges(['server'], reload)
  if (failed && !value) return <LoadFailed what={t('Settings')} why={why(failed)} retry={reload} />
  if (!value) return <Spinner />
  const change = async (shareLinks: boolean) => {
    try { await changeSettings(http, { values: { shareLinks } }); set({ ...value, shareLinks }) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  return (
    <Section title={t('Links for people without an account')} desc={t('Adults can make a link to pictures and videos. Whoever has the link sees those and nothing else, without signing in. It only works where this server can be reached: on your home network until you set up remote access.')}>
      <Row label={t('Allow links')} desc={t('Turning this off stops every existing link too.')}>
        <Switch label={t('Allow links')} checked={value.shareLinks} onChange={(v) => void change(v)} />
      </Row>
    </Section>
  )
}

function Links() {
  const me = useMe()
  const [all, setAll] = useState(false)
  return (
    <Section title={all ? t('Everyone’s links') : t('Your links')} desc={t('Links stay valid until their end date, or until you end them here. A link itself can’t be shown again: the server only keeps a fingerprint of it.')}>
      {me.role === 'admin' && <Tick checked={all} onChange={setAll} title={t('Show everyone’s links')} />}
      <LinkRows key={String(all)} all={all} />
    </Section>
  )
}

function LinkRows({ all }: { all: boolean }) {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => listShares(http, all ? { all: true } : {}))
  const end = async (l: Share) => {
    if (!await ask({ title: t('End the link to “{title}”?', { title: nameOf(l) }), body: t('Anyone who has it will no longer be able to open it.'), confirm: t('End link'), danger: true })) return
    try { await endShare(http, l.id); reload(); toast(t('Link ended')) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  const about = (l: Share) => [
    l.kind === 'photos' ? tn('{count} title', '{count} titles', l.items) : t('Single item'),
    all ? t('by {name}', { name: l.by.name }) : '',
    tn('opened {count} time', 'opened {count} times', l.opened),
    l.expiresAt ? t('until {date}', { date: date(l.expiresAt, { dateStyle: 'short' }) }) : t('no end date'),
    l.allowDownload ? t('downloads allowed') : '',
  ].filter(Boolean).join(' · ')
  if (failed && !value) return <LoadFailed what={t('Your links')} why={why(failed)} retry={reload} />
  if (!value) return <Spinner />
  if (!value.shares.length) return <p className="muted">{t('No links yet. Make one with Share on a picture or video.')}</p>
  return value.shares.map((l) => (
    <Row key={l.id} label={nameOf(l)} desc={about(l)}>
      <Button size="sm" onClick={() => void end(l)} aria-label={t('End the link to “{title}”', { title: nameOf(l) })}>{t('End link')}</Button>
    </Row>
  ))
}

const nameOf = (l: Share) => l.title ?? t('Something you can no longer see')
