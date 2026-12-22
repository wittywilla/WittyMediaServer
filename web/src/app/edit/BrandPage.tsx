// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Everything from one studio or network (WEB-585), across libraries or in one (?library=). The server draws no page for
// it. An administrator can change the name's logo here.

import { useState } from 'react'
import { Link, useParams, useSearchParams } from 'react-router-dom'
import { t, tn } from '../../i18n'
import { Button, LinkButton } from '../../ui/Button'
import { EmptyState } from '../../ui/EmptyState'
import { Field, Select } from '../../ui/Field'
import { browseTitles, getLibrary, getPicturePath, type BrowseOrder, type Item } from '../api/client.generated'
import { BASE } from '../api/http'
import { useReload } from '../forms'
import { useSession } from '../session'
import { LoadFailed, PageHead, Spinner } from '../ui/parts'
import { why } from '../words'
import { LogoChooser } from './LogoChooser'
import './edit.css'

const PAGE = 120
const sorts = (): { value: BrowseOrder; label: string }[] => [
  { value: 'title', label: t('Title A to Z') }, { value: 'newest', label: t('Newest') }, { value: 'oldest', label: t('Oldest') },
  { value: 'added', label: t('Recently added') }, { value: 'rating', label: t('Highest rated') }, { value: 'quality', label: t('Best quality') },
]

export function BrandPage() {
  const { kind = 'studio', name = '' } = useParams()
  const [params, setParams] = useSearchParams()
  const sort = sorts().find((s) => s.value === params.get('sort'))?.value ?? 'title'
  const library = params.get('library') ?? ''
  const brand = kind === 'network' ? 'network' : 'studio'
  // A new name, order or library starts the list afresh.
  const set = (value: BrowseOrder) => { const p = new URLSearchParams(params); p.set('sort', value); setParams(p, { replace: true }) }
  return <Titles key={[brand, name, sort, library].join('\n')} brand={brand} name={name} sort={sort} library={library} setSort={set} />
}

function Titles({ brand, name, sort, library, setSort }: { brand: 'studio' | 'network'; name: string; sort: BrowseOrder; library: string; setSort: (s: BrowseOrder) => void }) {
  const { http, me } = useSession()
  const [more, setMore] = useState<Item[]>([])
  const [busy, setBusy] = useState(false)
  const [failedMore, setFailedMore] = useState('')
  const [changing, setChanging] = useState(false)
  const query = { [brand]: name, sort, ...(library ? { library } : {}), limit: PAGE }
  const { value, failed, reload } = useReload(async () => ({
    page: await browseTitles(http, query),
    library: library ? await getLibrary(http, library).catch(() => null) : null,
  }))
  const items = [...(value?.page.items ?? []), ...more]
  const next = async () => {
    setBusy(true); setFailedMore('')
    try { const p = await browseTitles(http, { ...query, offset: items.length }); setMore((m) => [...m, ...p.items]) } catch (e) { setFailedMore(why(e)) } finally { setBusy(false) }
  }
  return (
    <>
      <PageHead title={name} desc={value ? [tn('{count} title', '{count} titles', value.page.total), value.library?.name].filter(Boolean).join(' · ') : undefined}
        actions={<>
          {me?.role === 'admin' && <Button onClick={() => setChanging(true)}>{t('Change logo')}</Button>}
          {library && <LinkButton to={`/brand/${brand}/${encodeURIComponent(name)}`}>{t('All libraries')}</LinkButton>}
        </>} />
      <div className="te-row">
        <Field label={t('Sort by')}><Select value={sort} onChange={(e) => setSort(e.target.value)} options={sorts()} /></Field>
      </div>
      {!value ? (failed ? <LoadFailed what={t('This page')} why={why(failed)} retry={reload} /> : <Spinner />)
        : items.length === 0 ? <EmptyState title={t('Nothing here')} text={t('Nothing on this server has this name any more.')} />
          : <div className="grid">{items.map((i) => (
            <Link key={i.id} className="card" to={(i.kind === 'show' ? '/show/' : '/item/') + encodeURIComponent(i.id)}>
              <div className="poster">{i.pictures?.poster && <img src={BASE + getPicturePath(i.pictures.poster, { w: 400 })} alt="" loading="lazy" />}</div>
              <div className="title"><bdi>{i.title}</bdi></div>
              {i.year ? <div className="sub">{i.year}</div> : null}
            </Link>
          ))}</div>}
      {failedMore && <p className="error" role="alert">{failedMore}</p>}
      {value && items.length < value.page.total && <p><Button busy={busy} onClick={() => void next()}>{t('Show more')}</Button></p>}
      <p><Link to={library ? `/library/${encodeURIComponent(library)}` : '/'}>{value?.library ? t('Back to {name}', { name: value.library.name }) : t('Back to home')}</Link></p>
      {changing && <LogoChooser kind={brand} name={name} close={() => setChanging(false)} onChanged={reload} />}
    </>
  )
}
