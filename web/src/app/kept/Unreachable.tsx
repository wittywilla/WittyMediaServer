// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The app's first page when the server can't be reached and something is kept on this device: what there is to watch, in
// the look the app last had, and the player for it. It goes on asking for the server by itself, but never while a film
// plays: that would take it away.
import { LanguageGlobe } from '../language/corner'
import { useEffect, useState } from 'react'
import { useLocation } from 'react-router-dom'
import { t } from '../../i18n'
import { IconRefresh } from '../../icons'
import { Button } from '../../ui/Button'
import { setSiteName, useHeadingFocus, useTitle } from '../ui/a11y'
import { Brand, BrandMark, type NameShown } from '../ui/parts'
import { keptFor } from './flag'
import { KeptPlayer } from './KeptPlayer'
import { useKept } from './keeper'
import { KeptList } from './KeptPage'
import { wearLook } from './shell'
import './kept.css'

export default function Unreachable({ retry }: { retry: () => void }) {
  const [server, setServer] = useState<NameShown>()
  const [dressed, setDressed] = useState(false)
  useEffect(() => { void wearLook().then((s) => { if (s) setSiteName(s.name); setServer(s) }).finally(() => setDressed(true)) }, [])
  const account = keptFor()?.account ?? ''
  const { pathname } = useLocation()
  const all = useKept(account)
  // The player's own address for a title that is here plays the copy.
  const [, where, id = ''] = /^\/(downloads|play)\/([^/]+)$/.exec(pathname) ?? []
  const item = decodeURIComponent(id)
  const playing = !!item && (where === 'downloads' || !!all?.some((k) => k.item === item && k.state === 'ready'))
  useEffect(() => {
    if (playing) return
    const timer = window.setInterval(retry, 5000)
    window.addEventListener('online', retry)
    return () => { window.clearInterval(timer); window.removeEventListener('online', retry) }
  }, [playing, retry])
  // Not for a moment in colors that aren't the person's.
  if (!dressed || !all) return null
  return playing ? <KeptPlayer key={item} account={account} item={item} /> : <List server={server} account={account} retry={retry} />
}

function List({ server, account, retry }: { server?: NameShown; account: string; retry: () => void }) {
  useTitle(t('Downloads'))
  useHeadingFocus('unreachable', true)
  return (
    <main className="kp-page kp-alone" id="main" tabIndex={-1}>
      <LanguageGlobe />
      <div className="sa-brand"><BrandMark server={server} /><Brand server={server} /></div>
      <header className="kp-head">
        <h1>{t('No connection to your server')}</h1>
        <p>{t('You can watch what is on this device. The rest comes back by itself once your server can be reached.')}</p>
        <Button icon={<IconRefresh />} onClick={retry}>{t('Try again')}</Button>
      </header>
      <KeptList account={account} away />
    </main>
  )
}
