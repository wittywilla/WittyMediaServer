// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useMemo, useState } from 'react'
import { WebLink } from '../../components/WebLink'
import { num, t, tn, tx } from '../../i18n'
import { Button } from '../../ui/Button'
import { Input } from '../../ui/Field'
import { getLicenseText, listLicenses, type LicensedComponent } from '../api/client.generated'
import { useReload } from '../forms'
import { useSession } from '../session'
import { LoadFailed, PageHead, Section, Spinner } from '../ui/parts'
import { why } from '../words'
import './lists.css'

// Everything in the server that someone else made, with its licence: the list is the server's own.

function Component({ c }: { c: LicensedComponent }) {
  const { http } = useSession()
  const [open, setOpen] = useState(false)
  const [text, setText] = useState('')
  const [failure, setFailure] = useState('')
  const toggle = () => {
    setOpen(!open)
    if (open || text) return
    setFailure('')
    getLicenseText(http, c.id).then((r) => setText(r.text), (e) => setFailure(why(e)))
  }
  const words = open ? t('Hide license') : t('Read license')
  return (
    <li className="lic-row">
      <div className="lic-head">
        <span className="lic-name"><bdi><WebLink href={c.url}>{c.name}</WebLink></bdi>{c.version && <bdi className="muted"> {c.version}</bdi>}</span>
        <bdi className="lic-tag">{c.license}</bdi>
        {c.hasText && <Button size="sm" variant="ghost" aria-expanded={open} aria-label={t('{action}: {name}', { action: words, name: c.name })} onClick={toggle}>{words}</Button>}
      </div>
      {c.note && <p className="lic-note muted">{tx(c.note)}</p>}
      {open && (failure
        ? <p className="lic-note" role="alert">{t('This license couldn’t be loaded.')} {failure}</p>
        : <pre className="lic-text" tabIndex={0} lang="en" dir="ltr" aria-label={t('The license of {name}', { name: c.name })}>{text || t('Loading…')}</pre>)}
    </li>
  )
}

export function Licenses() {
  const { http } = useSession()
  const list = useReload(() => listLicenses(http))
  const [find, setFind] = useState('')
  const q = find.trim().toLowerCase()
  const all = list.value?.components
  const shown = useMemo(() => (all ?? []).filter((c) => !q || c.name.toLowerCase().includes(q) || c.license.toLowerCase().includes(q)), [all, q])
  const totals = useMemo(() => {
    const n = new Map<string, number>()
    for (const c of all ?? []) if (c.hasText) n.set(c.license, (n.get(c.license) ?? 0) + 1)
    return [...n].sort((a, b) => b[1] - a[1])
  }, [all])
  const head = <PageHead title={t('Open-source licenses')} />
  if (!list.value) return <>{head}{list.failed ? <LoadFailed what={t('The list of licenses')} why={why(list.failed)} retry={list.reload} /> : <Spinner />}</>
  // What was installed for karaoke afterwards is listed too, but the server isn't built with it.
  const built = list.value.components.filter((c) => c.hasText && c.group !== 'karaoke').length
  return (
    <>
      {head}
      <Section>
        <div className="lic">
          <p className="lic-summary">
            {tn('WittyMediaServer itself, and every Witty module, is AGPL-3.0-or-later. It’s built with {count} open-source library, listed here with its full license text.', 'WittyMediaServer itself, and every Witty module, is AGPL-3.0-or-later. It’s built with {count} open-source libraries, all listed here with their full license text.', built)}
          </p>
          <ul className="lic-totals" aria-label={t('Libraries by license')}>
            {totals.map(([license, n]) => <li key={license} className="lic-tag">{num(n)} <bdi>{license}</bdi></li>)}
          </ul>
          <Input className="lists-find" type="search" aria-label={t('Find a component or license')} placeholder={t('Find a component or license')} value={find} onChange={(e) => setFind(e.target.value)} />
          <p className="muted" role="status">{q && !shown.length ? t('Nothing here matches.') : ''}</p>
          {list.value.groups.map((g) => {
            const rows = shown.filter((c) => c.group === g.id)
            if (!rows.length) return null
            // The long list of libraries waits to be opened; the rest are worth reading as they are.
            return (
              <details key={g.id + !!q} className="lic-group" open={!!q || rows.length <= 30}>
                <summary><b>{tx(g.title)}</b> <span className="muted">({num(rows.length)})</span></summary>
                <p className="lic-about muted">{tx(g.about)}</p>
                <ul className="lic-list">{rows.map((c) => <Component key={c.id} c={c} />)}</ul>
              </details>
            )
          })}
        </div>
      </Section>
    </>
  )
}
