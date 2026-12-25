// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import type { ReactNode } from 'react'
import { t } from '../../i18n'
import { toast } from '../../ui/Toast'
import { changeSettings, getKaraokeStatus, getSettings } from '../api/client.generated'
import { useReload } from '../forms'
import { waysOf } from '../music/ways'
import { useSession } from '../session'
import { VoiceWays } from '../settings/Lyrics'
import { Tick } from '../ui/parts'
import { why } from '../words'

/** Setup's step about music: lyrics from online, and the ways karaoke removes the voice. */
export function MusicStep({ head, actions }: { head: ReactNode; actions: ReactNode }) {
  return (
    <section className="su-narrow">
      {head}
      <LyricsQuestion />
      <KaraokeVoices />
      {actions}
    </section>
  )
}

// What the server says it can do with a song's singer; nothing is shown until it has said.
function KaraokeVoices() {
  const { http } = useSession()
  const { value, failed } = useReload(() => getKaraokeStatus(http))
  const ways = waysOf(value)
  if (!ways.length && !failed) return null
  return (
    <>
      <h2 className="su-gap">{t('Karaoke voices')}</h2>
      <p className="muted">{t('What this server can use to take the singer out of a song.')}</p>
      {ways.length ? <div className="set-card su-ways"><VoiceWays ways={ways} /></div> : <p className="muted">{why(failed)}</p>}
    </>
  )
}

// The question about lyrics in fewer words, saved as it is answered. It shows what is saved, so coming back keeps it.
function LyricsQuestion() {
  const { http } = useSession()
  const { value, set, failed } = useReload(() => getSettings(http))
  if (!value) return failed ? <p className="muted">{why(failed)}</p> : null
  const put = async (on: boolean) => {
    set({ ...value, lyricsOnline: on })
    try { set(await changeSettings(http, { lyricsOnline: on })) } catch (e) { set(value); toast(why(e), { tone: 'danger' }) }
  }
  return (
    <div className="su-ticks">
      <Tick checked={value.lyricsOnline} onChange={(v) => void put(v)} title={t('Find lyrics online')}
        text={t('From LRCLIB, a free and open database. When someone opens the lyrics of a song with none of its own, your server sends LRCLIB its artist, title, album and length, and keeps the answer on this server. The words belong to their writers.')} />
    </div>
  )
}
