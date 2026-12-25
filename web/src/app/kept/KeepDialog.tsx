// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Keeping one title on this device: which size, with what each takes and what there is room for; and once it is chosen,
// how it goes, with pausing and taking it away. Opened from the title's "…" menu and from the line under its buttons.
import { useEffect, useId, useRef, useState } from 'react'
import { t } from '../../i18n'
import { fileSizeText } from '../../sizeText'
import { Button, LinkButton } from '../../ui/Button'
import { Dialog } from '../../ui/Overlay'
import { getItem, getOfflineSizes, type Item, type OfflineSize } from '../api/client.generated'
import { useSession } from '../session'
import { Bar, Spinner } from '../ui/parts'
import { why } from '../words'
import { goOnWith, keep, pause, playsAsItIs, useKept } from './keeper'
import { firstPick, fits, percent, playable, room } from './model.ts'
import { listKept } from './store.ts'
import { takeAway } from './takeAway'
import { howKept, qualityName } from './words'
import './kept.css'

type Offer = { item: Item; show?: Item; season?: Item; sizes: OfflineSize[]; left: number | null }

export default function KeepDialog({ itemId, onClose }: { itemId: string; onClose: () => void }) {
  const { http, me } = useSession()
  const all = useKept(me?.id)
  const k = all?.find((x) => x.item === itemId)
  const [offer, setOffer] = useState<Offer | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const [chosen, setChosen] = useState('')
  const [again, setAgain] = useState(0)
  const name = useId()
  const body = useRef<HTMLDivElement | null>(null)
  // The sizes are only asked for while there is a choice to make.
  const choosing = all !== null && !k
  useEffect(() => {
    if (!choosing || !me) return
    let on = true
    setFailed(null); setOffer(null)
    void (async () => {
      const [item, { sizes }, asItIs, estimate, kept] = await Promise.all([
        getItem(http, itemId), getOfflineSizes(http, itemId),
        // The file itself is only offered where this browser opens it: anything else would sit here unwatchable.
        playsAsItIs(http, itemId).catch(() => false), navigator.storage.estimate(), listKept(),
      ])
      const above: Item[] = []
      if (item.kind === 'episode') for (let at = item.parentId; at && above.length < 2; at = above[above.length - 1].parentId) above.push(await getItem(http, at))
      const left = room(estimate, kept)
      const usable = sizes.filter((s) => s.quality !== 'original' || asItIs)
      if (!on) return
      setOffer({ item, show: above.find((a) => a.kind === 'show'), season: above.find((a) => a.kind === 'season'), sizes: usable, left })
      setChosen(firstPick(usable, left)?.quality ?? '')
    })().catch((e) => { if (on) setFailed(e) })
    return () => { on = false }
  }, [choosing, http, itemId, me, again])
  // What the dialog holds changes under the person's hands: the focus stays in it.
  const step = k ? k.state : failed ? 'failed' : offer ? 'offer' : 'wait'
  useEffect(() => {
    const box = body.current?.closest<HTMLElement>('[role="dialog"]')
    if (!box || step === 'wait' || (box.contains(document.activeElement) && document.activeElement !== box && !document.activeElement?.closest('.ui-dialog-head'))) return
    // Never on what takes the download away: a second press of OK would.
    (box.querySelector<HTMLElement>('input:checked, .actions .btn.primary') ?? box.querySelector<HTMLElement>('.actions .btn'))?.focus()
  }, [step])

  const size = offer?.sizes.find((s) => s.quality === chosen)
  const begin = () => { if (offer && size && me) void keep(http, me.id, offer, size) }
  const title = k?.title ?? offer?.item.title
  const heading = k?.state === 'ready' ? t('On this device') : k?.state === 'failed' ? t('Download failed') : t('Download to this device')

  return (
    <Dialog title={heading} onClose={onClose} className="kp-dialog" description={title && <bdi>{title}</bdi>}
      actions={k ? <>
        <Button variant="ghost" onClick={() => void takeAway(k).then((gone) => { if (gone && k.state !== 'failed') onClose() })}>{k.state === 'ready' ? t('Remove from this device') : k.state === 'failed' ? t('Choose another size') : t('Cancel the download')}</Button>
        {k.state === 'paused' ? <Button variant="primary" onClick={() => void goOnWith(k.key)}>{t('Resume')}</Button>
          : k.state === 'failed' ? <Button variant="primary" onClick={() => void goOnWith(k.key)}>{t('Try again')}</Button>
            : k.state === 'ready' ? <LinkButton variant="primary" to={playable(k, Date.now()) ? '/downloads/' + encodeURIComponent(k.item) : '/downloads'} onClick={onClose}>{playable(k, Date.now()) ? t('Play from this device') : t('Downloads')}</LinkButton>
              : <><Button variant="ghost" onClick={() => void pause(k.key)}>{t('Pause')}</Button><Button variant="primary" onClick={onClose}>{t('Done')}</Button></>}
      </> : failed ? <><Button variant="ghost" onClick={onClose}>{t('Close')}</Button><Button variant="primary" onClick={() => setAgain((n) => n + 1)}>{t('Try again')}</Button></>
        : offer && <><Button variant="ghost" onClick={onClose}>{t('Cancel')}</Button><Button variant="primary" disabled={!size} onClick={begin}>{t('Download')}</Button></>}>
      <div ref={body} className="kp-body">
        {k ? <>
          <p role="status">{howKept(k, Date.now())}</p>
          {k.state !== 'ready' && k.state !== 'failed' && <Bar value={percent(k)} label={t('Download')} />}
          {k.state !== 'ready' && k.state !== 'failed' && k.state !== 'paused' && <p className="kp-note">{t('It goes on while this app is open in a tab, and carries on where it was the next time you open it.')}</p>}
        </> : failed ? <p role="alert">{why(failed)}</p> : !offer ? <Spinner /> : !offer.sizes.length ? <p role="alert">{t('The server has no copy this browser can play.')}</p> : <>
          <fieldset className="kp-sizes">
            <legend>{t('Size')}</legend>
            {offer.sizes.map((s) => {
              const ok = fits(s.bytes, offer.left)
              return (
                <label key={s.quality} className={'kp-size' + (s.quality === chosen ? ' on' : '')}>
                  <input type="radio" name={name} value={s.quality} checked={s.quality === chosen} disabled={!ok} onChange={() => setChosen(s.quality)} />
                  <span className="kp-size-name">{qualityName(s)}</span>
                  {(!ok || s.ready) && <span className="kp-size-note">{ok ? t('Ready to download') : t('Not enough room')}</span>}
                  <span className="kp-size-bytes">{s.ready ? fileSizeText(s.bytes) : t('about {size}', { size: fileSizeText(s.bytes) })}</span>
                </label>
              )
            })}
          </fieldset>
          <div className="kp-notes">
            {offer.left !== null && <p>{t('This browser has room for {size} more.', { size: fileSizeText(offer.left) })}</p>}
            {size && !size.ready && <p>{t('The server prepares this size first, which can take a while for a long movie.')}</p>}
            <p>{t('Without a connection a download plays until the date shown with it. Opening this app with a connection moves that date on.')}</p>
          </div>
        </>}
      </div>
    </Dialog>
  )
}
