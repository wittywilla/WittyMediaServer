// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What a title's page says of its download: an entry in its "…" menu, and once there is one, a line under its buttons.
import { lazy, Suspense, useEffect, useState } from 'react'
import { Link } from 'react-router-dom'
import { t } from '../../i18n'
import { IconCheck, IconDownload, IconInfo } from '../../icons'
import { offerTitleActions } from '../../sdui/render/detailActions'
import { useSession } from '../session'
import { Bar } from '../ui/parts'
import { useKept } from './keeper'
import { percent } from './model.ts'
import { howKept, menuKept } from './words'
import './kept.css'

const KeepDialog = lazy(() => import('./KeepDialog'))

export default function KeptTitle({ item }: { item: string }) {
  const { me } = useSession()
  const k = useKept(me?.id)?.find((x) => x.item === item)
  const [open, setOpen] = useState(false)
  const label = menuKept(k)
  useEffect(() => {
    offerTitleActions('kept', [{ key: 'download', label, icon: <IconDownload />, onSelect: () => setOpen(true), dialog: true }])
    return () => offerTitleActions('kept', [])
  }, [label])
  return (<>
    {k && (
      <div><div className="kp-line">
        <button type="button" className={'kp-line-main' + (k.state === 'failed' ? ' bad' : '')} aria-haspopup="dialog" onClick={() => setOpen(true)}>
          {k.state === 'ready' ? <IconCheck /> : k.state === 'failed' ? <IconInfo /> : <IconDownload />}
          <span>{k.state === 'ready' || k.state === 'failed' ? <><strong>{menuKept(k)}</strong><span>{howKept(k, Date.now())}</span></> : <strong>{howKept(k, Date.now())}</strong>}</span>
        </button>
        <Link to="/downloads">{t('All downloads')}</Link>
        {k.state !== 'ready' && k.state !== 'failed' && <Bar value={percent(k)} label={t('Download')} />}
      </div></div>
    )}
    {open && <Suspense fallback={null}><KeepDialog itemId={item} onClose={() => setOpen(false)} /></Suspense>}
  </>)
}
