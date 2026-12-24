// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Like and dislike. A guest's account keeps none.

import { useEffect, useState } from 'react'
import { num, t } from '../../i18n'
import { Button } from '../../ui/Button'
import { IconDislike, IconLike } from '../../icons'
import { toast } from '../../ui/Toast'
import { setReaction, type Video } from '../api/client.generated'
import { useMe, useSession } from '../session'
import { why } from '../words'

/** Like and dislike: beside the words under a video, or as round buttons over an upright one (`rail`). */
export function Reactions({ video, rail }: { video: Video; rail?: boolean }) {
  const { http } = useSession()
  const me = useMe()
  const [mine, setMine] = useState(video.reaction)
  useEffect(() => setMine(video.reaction), [video])
  const may = !!me && me.role !== 'guest'
  const set = async (value: number) => {
    try { setMine((await setReaction(http, video.item.id, { value: mine === value ? 0 : value })).value) } catch (e) { toast(why(e), { tone: 'danger' }) }
  }
  const likes = video.likes - (video.reaction === 1 ? 1 : 0) + (mine === 1 ? 1 : 0)
  if (rail) return (
    <div className="br-rate" role="group" aria-label={t('Rate this video')}>
      <button type="button" className="br-act" aria-pressed={mine === 1} disabled={!may} onClick={() => void set(1)}><i><IconLike /></i><span className="sr-only">{t('Like')} </span>{num(likes + video.origLikes)}</button>
      <button type="button" className="br-act" aria-pressed={mine === -1} disabled={!may} onClick={() => void set(-1)}><i><IconDislike /></i>{t('Dislike')}</button>
    </div>
  )
  return (
    <div className="br-tools" role="group" aria-label={t('Rate this video')}>
      <Button size="sm" variant={mine === 1 ? 'primary' : 'default'} aria-pressed={mine === 1} disabled={!may} onClick={() => void set(1)}><IconLike /> {t('Like')} {num(likes + video.origLikes)}</Button>
      <Button size="sm" variant={mine === -1 ? 'primary' : 'default'} aria-pressed={mine === -1} disabled={!may} onClick={() => void set(-1)}><IconDislike /> {t('Dislike')}</Button>
    </div>
  )
}
