// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The page at play/disc/:module/:item: a disc played full screen through its module's routes. Item pages start a disc
// by going here, so the address can be opened again or shared. The address says how to start (see discQuery); the
// viewer's viewing settings, kept per disc or for everything, are the rest. The player itself is the app's player host's
// (app/player): this page hands it over, so the disc keeps playing, docked, when the viewer goes back.
import { useEffect, useMemo, useState } from 'react'
import { useLocation, useNavigate, useParams } from 'react-router-dom'
import { t } from '../../i18n'
import { getItem, saveDiscTitle, saveProgress } from '../../app/api/client.generated'
import { progressOf } from '../../app/player/media'
import { usePlayerHostActions } from '../../app/player/PlayerHost'
import { useSession } from '../../app/session'
import ViewSettings from '../ViewSettings'
import { discMemory, rememberDisc, useViewPrefs, type DiscMemory } from '../viewPrefs'
import DiscPlayer from './DiscPlayer'
import { moduleBase } from './reach'
import { discKey, discPrefsOf, discQuery, viewChangeOf } from './view'

export default function DiscRoute() {
  const { module = '', item = '' } = useParams()
  const { http, me } = useSession()
  const go = useNavigate()
  const { search } = useLocation()
  const key = discKey(module, item)
  const view = useViewPrefs(key)
  // The address is read once for a disc: the player keeps what it started with.
  const q = useMemo(() => discQuery(search), [search])
  // Tracks a module doesn't keep itself are kept here, each person's apart.
  const memoryKey = discKey(`${me?.id ?? ''}/${module}`, `person:${item}`)
  const memory = useMemo(() => discMemory(memoryKey), [memoryKey])
  const prefs = useMemo(() => {
    const p = discPrefsOf(view.prefs)
    const withStart = q.startPref ? { ...p, start: q.startPref } : p
    // The disc's own insert effect (its "Disc settings", for everyone) wins over the viewer's; drive sounds need it on.
    if (q.fx === undefined) return withStart
    return { ...withStart, insertAnimation: q.fx, driveSounds: q.fx && withStart.driveSounds }
  }, [view.prefs, q.startPref, q.fx])
  const back = () => { if (window.history.length > 1) go(-1); else go('/') }
  const base = moduleBase(module)
  const host = usePlayerHostActions()
  const { pathname } = useLocation()
  const playable = !!base && !!item
  // What the library calls it: a disc's own label is seldom more than capitals.
  const [named, setNamed] = useState<{ item: string; title: string } | null>(null)
  useEffect(() => {
    if (!playable) return
    let gone = false
    getItem(http, item).then((i) => { if (!gone) setNamed({ item, title: i.title }) }, () => { /* the disc's own label is shown */ })
    return () => { gone = true }
  }, [http, item, playable])
  const title = named?.item === item ? named.title : undefined
  // Registered on every render: the host draws the latest, and keeps the same player mounted when it is the same disc.
  useEffect(() => {
    if (!playable) return
    host.register({
      kind: 'disc', id: `${module}/${item}`, route: pathname, to: pathname + search,
      render: ({ docked, dock, expand, close }) => (
        <DiscPlayer http={http} base={base} item={item} title={title} mini={docked} onMinimize={dock} onExpand={expand} onClose={close}
          start={q.start} resumeSec={q.resumeSec} insert={q.insert} prefs={prefs} memory={memory}
          onPrefs={(c) => view.update(viewChangeOf(c), view.scope)}
          onMemory={(m: DiscMemory) => rememberDisc(memoryKey, m)}
          // Kept as a film played from a file is, by the same call and the same rule for what counts as watched. A series
          // disc's episode keeps a place of its own.
          onProgress={(p) => {
            const kept = p.episodes
              ? saveDiscTitle(http, item, String(p.ttn), { positionMs: Math.round(p.positionSec * 1000), runtimeMs: Math.round(p.durationSec * 1000), episodes: p.episodes })
              : saveProgress(http, item, progressOf(p.positionSec, p.durationSec))
            void kept.catch(() => {})
          }}
          angle={q.angle} parental={q.parental} audioLanguage={q.audioLanguage} subtitleLanguage={q.subtitleLanguage} audioStream={q.audioStream} subtitleStream={q.subtitleStream}
          settings={(closeSettings) => (
            <ViewSettings prefs={view.prefs} scope={view.scope} isDisc show3D onClose={closeSettings}
              onChange={(p) => view.update(p, view.scope)} onScope={view.setScope} />
          )} />
      ),
    })
  })
  if (!playable) {
    return (
      <div className="dp-msg" role="alert">
        <div className="box">{t('This isn’t a disc that can be played.')}<br />
          <button type="button" className="dp-btn" autoFocus onClick={back}>{t('Back')}</button>
        </div>
      </div>
    )
  }
  return null
}
