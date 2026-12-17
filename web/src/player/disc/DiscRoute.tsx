// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The page at play/disc/:module/:item: a disc played full screen through its module's routes. Item pages start a disc
// by going here, so the address can be opened again or shared. The address says how to start (see discQuery); the
// viewer's viewing settings, kept per disc or for everything, are the rest.
import { useMemo } from 'react'
import { useLocation, useNavigate, useParams } from 'react-router-dom'
import { t } from '../../i18n'
import { useSession } from '../../app/session'
import ViewSettings from '../ViewSettings'
import { discMemory, rememberDisc, useViewPrefs, type DiscMemory } from '../viewPrefs'
import DiscPlayer from './DiscPlayer'
import { moduleBase } from './reach'
import { discKey, discPrefsOf, discQuery, viewChangeOf } from './view'

export default function DiscRoute() {
  const { module = '', item = '' } = useParams()
  const { http } = useSession()
  const go = useNavigate()
  const { search } = useLocation()
  const key = discKey(module, item)
  const view = useViewPrefs(key)
  // The address is read once for a disc: the player keeps what it started with.
  const q = useMemo(() => discQuery(search), [search])
  const memory = useMemo(() => discMemory(key), [key])
  const prefs = useMemo(() => {
    const p = discPrefsOf(view.prefs)
    const withStart = q.startPref ? { ...p, start: q.startPref } : p
    // The disc's own insert effect (its "Disc settings", for everyone) wins over the viewer's; drive sounds need it on.
    if (q.fx === undefined) return withStart
    return { ...withStart, insertAnimation: q.fx, driveSounds: q.fx && withStart.driveSounds }
  }, [view.prefs, q.startPref, q.fx])
  const back = () => { if (window.history.length > 1) go(-1); else go('/') }
  const base = moduleBase(module)
  if (!base || !item) {
    return (
      <div className="dp-msg" role="alert">
        <div className="box">{t('This isn’t a disc that can be played.')}<br />
          <button type="button" className="dp-btn" onClick={back}>{t('Back')}</button>
        </div>
      </div>
    )
  }
  return (
    <DiscPlayer http={http} base={base} item={item} onClose={back}
      start={q.start} insert={q.insert} prefs={prefs} memory={memory}
      onPrefs={(c) => view.update(viewChangeOf(c), view.scope)}
      onMemory={(m: DiscMemory) => rememberDisc(key, m)}
      angle={q.angle} audioLanguage={q.audioLanguage} subtitleLanguage={q.subtitleLanguage} audioStream={q.audioStream} subtitleStream={q.subtitleStream}
      settings={(close) => (
        <ViewSettings prefs={view.prefs} scope={view.scope} isDisc show3D onClose={close}
          onChange={(p) => view.update(p, view.scope)} onScope={view.setScope} />
      )} />
  )
}
