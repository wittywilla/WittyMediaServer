// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The logo of a studio, network or streaming service (WEB-664, the brand pages' piece of WEB-585): choose among what a
// source has, use one already downloaded, upload your own, show the name alone, or look again.

import { useRef, useState, type FormEvent } from 'react'
import { Link } from 'react-router-dom'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { Input } from '../../ui/Field'
import { ask, Dialog } from '../../ui/Overlay'
import { toast } from '../../ui/Toast'
import {
  changeLogo, getLogoImagePath, getLogoPreviewPath, getLogoService, listLogoCandidates, lookupLogos, uploadLogo,
  type Logo, type LogoCandidates, type LogoChange, type LogoKind,
} from '../api/client.generated'
import { BASE } from '../api/http'
import { useReload } from '../forms'
import { useSession } from '../session'
import { Spinner } from '../ui/parts'
import { why } from '../words'
import { LogoDrawn } from './LogoDrawn'
import { AdminOnly } from './common'

type Props = { kind: LogoKind; name: string; close: () => void; onChanged?: () => void }

const TYPES = ['image/png', 'image/jpeg', 'image/gif', 'image/webp', 'image/svg+xml'] as const

export function LogoChooser(props: Props) {
  return <AdminOnly heading={t('Change logo')} close={props.close}><Loaded {...props} /></AdminOnly>
}

function Loaded(props: Props) {
  const { http } = useSession()
  const { value, failed } = useReload(async () => {
    const [found, service] = await Promise.all([lookupLogos(http, { logos: [{ kind: props.kind, name: props.name }] }), getLogoService(http)])
    return { logo: found.logos[0], service }
  })
  if (!value?.logo || value.logo.id === '0') {
    return <Dialog title={t('Change the logo of {name}', { name: props.name })} onClose={props.close}>
      {failed ? <p className="error" role="alert">{why(failed)}</p> : value ? <p>{t('There’s no logo to change for this name yet.')}</p> : <Spinner />}
    </Dialog>
  }
  return <Chooser {...props} logo={value.logo} downloads={value.service.consent === 'yes'} />
}

function Chooser({ name, close, onChanged, logo: first, downloads }: Props & { logo: Logo; downloads: boolean }) {
  const { http } = useSession()
  const [logo, setLogo] = useState(first)
  const [query, setQuery] = useState('')
  const [found, setFound] = useState<LogoCandidates | null>(null)
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState('')
  const file = useRef<HTMLInputElement>(null)
  const run = async (what: () => Promise<void>) => {
    setBusy(true); setErr('')
    try { await what() } catch (e) { setErr(why(e)) } finally { setBusy(false) }
  }
  const took = (l: Logo) => { setLogo(l); onChanged?.(); toast(t('Logo changed')) }
  const change = (body: LogoChange) => run(async () => took(await changeLogo(http, logo.id, body)))
  const search = (e: FormEvent) => {
    e.preventDefault()
    void run(async () => setFound(await listLogoCandidates(http, logo.id, query.trim() ? { q: query.trim() } : {})))
  }
  const forget = async () => {
    if (!await ask({ title: t('Forget the logo of {name}?', { name }), body: t('Its picture is no longer shown anywhere on this server: the name is shown instead. A picture you uploaded would have to be uploaded again.'), confirm: t('Forget the logo'), danger: true })) return
    await change({ status: 'text' })
  }
  const license = (l: { license?: string; licenseUrl?: string; credit?: string }) => (
    <span className="muted">
      {l.licenseUrl ? <a href={l.licenseUrl} target="_blank" rel="noreferrer noopener">{l.license}</a> : l.license || t('License not recorded')}
      {l.credit ? ' · ' + l.credit : ''}
    </span>
  )
  return (
    <Dialog title={t('Change the logo of {name}', { name })} size="wide" onClose={close} actions={<Button variant="primary" onClick={close}>{t('Done')}</Button>}>
      <div className="te-stack">
        {logo.has && !logo.opaque ? <LogoDrawn key={logo.version} http={http} logo={logo} busy={busy} types={TYPES} run={run} took={took} refuse={setErr} />
          : logo.has ? <div className="te-row"><img style={{ maxBlockSize: '5rem', maxInlineSize: '100%' }} src={BASE + getLogoImagePath(logo.id, { variant: 'original' }) + '&v=' + logo.version} alt={t('The logo now')} />{license(logo)}</div>
          : <p className="muted">{t('No picture: the name is shown.')}</p>}
        {!downloads && <p className="muted">{t('Downloading logos is off. Uploading your own works without it.')} <Link to="/settings" onClick={close}>{t('Open settings')}</Link></p>}
        <div className="te-row">
          <Button size="sm" disabled={busy} onClick={() => file.current?.click()}>{t('Upload your own')}</Button>
          <input ref={file} type="file" hidden accept={TYPES.join(',')} aria-label={t('Upload a logo')}
            onChange={(e) => {
              const f = e.target.files?.[0]; e.target.value = ''
              const type = TYPES.find((x) => x === f?.type)
              if (!f) return
              if (!type || f.size > 8 * 1024 * 1024) { setErr(t('Choose a picture of at most 8 MB.')); return }
              void run(async () => took(await uploadLogo(http, logo.id, f, type)))
            }} />
          {downloads && <Button size="sm" variant="ghost" disabled={busy} onClick={() => void change({ status: 'pending' })}>{t('Look again')}</Button>}
          {logo.status !== 'text' && <Button size="sm" variant="ghost" disabled={busy} onClick={() => void forget()}>{t('Forget the logo')}</Button>}
        </div>
        {downloads && (
          <form className="te-row" onSubmit={search}>
            <Input aria-label={t('Search by name')} placeholder={name} maxLength={200} value={query} onChange={(e) => setQuery(e.target.value)} />
            <Button type="submit" busy={busy}>{t('Search')}</Button>
          </form>
        )}
        {found && <>
          <p role="status">{found.candidates.length ? t('Choose one.') : t('Nothing found')}</p>
          <ul className="te-grid">
            {found.candidates.map((c) => (
              <li key={c.source + c.sourceId}>
                <button type="button" aria-pressed={false} disabled={busy} onClick={() => void change({ sourceId: c.sourceId, q: query.trim() || name })} aria-label={t('Use this logo: {name}, {license}', { name: c.name, license: c.license })}>
                  <img src={BASE + getLogoPreviewPath({ src: c.imageUrl })} alt="" loading="lazy" /><bdi>{c.name}</bdi>
                  {!c.exact && <span className="muted">{t('A close name, so check it’s the right one')}</span>}
                </button>
                {license(c)} <a href={c.pageUrl} target="_blank" rel="noreferrer noopener">{t('Its page')}</a>
              </li>
            ))}
          </ul>
          {found.downloaded.length > 0 && <>
            <h3>{t('Already downloaded on this server')}</h3>
            <ul className="te-grid">
              {found.downloaded.map((l) => (
                <li key={l.id}>
                  <button type="button" aria-pressed={false} disabled={busy} onClick={() => void change({ copyFrom: l.id })} aria-label={t('Use the logo of {name}', { name: l.name })}>
                    <img src={BASE + getLogoImagePath(l.id, { variant: l.opaque ? 'original' : 'white' })} alt="" loading="lazy" /><bdi>{l.name}</bdi>
                  </button>
                  {license(l)}
                </li>
              ))}
            </ul>
          </>}
        </>}
        {err && <p className="error" role="alert">{err}</p>}
      </div>
    </Dialog>
  )
}
