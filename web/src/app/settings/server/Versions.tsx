// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The same movie held twice: what is joined into one title, and what looks like it could be. Nothing is joined without
// a yes, and no media file is ever changed.
import { useState } from 'react'
import { Link } from 'react-router-dom'
import { num, t } from '../../../i18n'
import { Button } from '../../../ui/Button'
import { ask } from '../../../ui/Overlay'
import { toast } from '../../../ui/Toast'
import { detachItem, getVersions, joinVersions, listLibraries, type VersionCopy } from '../../api/client.generated'
import { useChanges } from '../../events'
import { useReload } from '../../forms'
import { useSession } from '../../session'
import { LoadFailed, PageHead, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import './server.css'

const size = (n: number) => (n >= 1 << 30 ? t('{n} GB', { n: num(n / (1 << 30), { maximumFractionDigits: 1 }) }) : n >= 1 << 20 ? t('{n} MB', { n: num(Math.round(n / (1 << 20))) }) : '')
const about = (c: VersionCopy, library: string) =>
  [c.label, c.height ? c.height + 'p' : '', c.runtimeMs ? t('{count} min', { count: Math.max(1, Math.round(c.runtimeMs / 60000)) }) : '', size(c.sizeBytes), library].filter(Boolean).join(' · ')
const named = (c: VersionCopy) => c.title + (c.year ? ` (${c.year})` : '')
const page = (c: VersionCopy) => '/item/' + encodeURIComponent(c.id)

export function Versions() {
  const { http } = useSession()
  const [busy, setBusy] = useState('')
  const libraries = useReload(() => listLibraries(http))
  const overview = useReload(() => getVersions(http))
  useChanges(['items'], overview.reload)
  const names = new Map((libraries.value?.libraries ?? []).map((l) => [l.id, l.name]))
  const run = async (key: string, work: () => Promise<unknown>, done: string) => {
    setBusy(key)
    try { await work(); toast(done) } catch (e) { toast(why(e), { tone: 'danger' }) } finally { setBusy(''); overview.reload() }
  }
  const join = async (copies: VersionCopy[], main: VersionCopy) => {
    const ids = [main.id, ...copies.filter((c) => c.id !== main.id).map((c) => c.id)]
    if (!await ask({
      title: t('Join these as one title?'),
      body: t('{title} will be listed once. Each device plays the file that suits it, and everyone’s place and watched mark are shared. A person who may not see one of these files won’t see the title at all. No file is changed.', { title: named(main) }),
      confirm: t('Join'),
    })) return
    await run(main.id, () => joinVersions(http, { ids }), t('{title} is now one title', { title: named(main) }))
  }
  const part = async (copy: VersionCopy, main: VersionCopy) => {
    if (!await ask({
      title: t('List this file on its own again?'),
      body: t('It becomes a title of its own, with nothing watched yet. The place and watched mark stay with {title}.', { title: named(main) }),
      confirm: t('Part'),
    })) return
    await run(copy.id, () => detachItem(http, copy.id), t('Parted'))
  }

  const head = <PageHead title={t('Versions')} desc={t('One movie held twice, such as in two qualities, can be listed once. Nothing is joined until you say so, and no file is changed.')} />
  const view = overview.value
  if (!view) return <>{head}{overview.failed ? <LoadFailed what={t('Versions')} why={why(overview.failed)} retry={overview.reload} /> : <Spinner />}</>
  return (
    <>
      {head}
      {overview.failed != null && <p className="set-note bad" role="alert">{why(overview.failed)}</p>}
      <Section id="versions-likely" title={t('Likely the same')} desc={t('These have the same name and year, or were matched to the same movie. Look before joining: a remake or a longer cut can look alike.')}>
        {view.likely.length === 0 ? <p className="srv-muted">{t('Nothing looks doubled.')}</p> : (
          <ul className="srv-rows">
            {view.likely.map((g) => <Likely key={g.copies.map((c) => c.id).join()} copies={g.copies} names={names} busy={busy} join={(main) => void join(g.copies, main)} />)}
          </ul>
        )}
      </Section>
      <Section id="versions-joined" title={t('Joined')} desc={t('Titles that play from more than one file.')}>
        {view.joined.length === 0 ? <p className="srv-muted">{t('No titles are joined yet.')}</p> : (
          <ul className="srv-rows">
            {view.joined.map(({ copies: [main, ...others] }) => (
              <li key={main.id} className="srv-row">
                <div>
                  <b><Link to={page(main)}>{named(main)}</Link></b>
                  <span className="srv-muted">{[t('Main'), about(main, names.get(main.libraryId) ?? '')].join(' · ')}</span>
                  <ul className="srv-list">
                    {others.map((c) => (
                      <li key={c.id} className="srv-row">
                        <div><bdi>{c.title}</bdi><span className="srv-muted">{about(c, names.get(c.libraryId) ?? '')}</span></div>
                        <Button size="sm" busy={busy === c.id} onClick={() => void part(c, main)} aria-label={t('{action}: {title}', { action: t('Part'), title: about(c, c.title) })}>{t('Part')}</Button>
                      </li>
                    ))}
                  </ul>
                </div>
              </li>
            ))}
          </ul>
        )}
      </Section>
    </>
  )
}

function Likely({ copies, names, busy, join }: { copies: VersionCopy[]; names: Map<string, string>; busy: string; join: (main: VersionCopy) => void }) {
  const [chosen, setChosen] = useState(copies[0].id)
  const main = copies.find((c) => c.id === chosen) ?? copies[0]
  return (
    <li className="srv-row">
      <fieldset className="srv-pick">
        <legend><b>{named(main)}</b></legend>
        {copies.map((c) => (
          <label key={c.id}>
            <input type="radio" name={'main-' + copies[0].id} checked={c.id === main.id} onChange={() => setChosen(c.id)} />
            <span>
              <bdi>{named(c)}</bdi>
              <span className="srv-muted">{[c.id === main.id ? t('Main') : '', about(c, names.get(c.libraryId) ?? '')].filter(Boolean).join(' · ')}</span>
            </span>
          </label>
        ))}
      </fieldset>
      <div className="srv-row-actions">
        <Button size="sm" busy={busy === main.id} onClick={() => join(main)} aria-label={t('{action}: {title}', { action: t('Join'), title: named(main) })}>{t('Join')}</Button>
      </div>
    </li>
  )
}
