// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The programs modules have running now, each shut in a room of its own by the server, and a way to end one.
import { useEffect, useRef, useState } from 'react'
import { date, list, t } from '../../../i18n'
import { IconRefresh } from '../../../icons'
import { Button } from '../../../ui/Button'
import { Dialog } from '../../../ui/Overlay'
import { EmptyState } from '../../../ui/EmptyState'
import { endModuleRoom, listModuleRooms, type ModuleRoom } from '../../api/client.generated'
import { Failed } from '../../api/http'
import { useReload } from '../../forms'
import { useSession } from '../../session'
import { LoadFailed, PageHead, Row, Section, Spinner } from '../../ui/parts'
import { why } from '../../words'
import { spanText } from '../logs/words'
import { Back } from './ModulePage'

const LOOK_AGAIN_MS = 10_000

export function Rooms() {
  const { http } = useSession()
  const { value, failed, reload } = useReload(() => listModuleRooms(http))
  const [ending, setEnding] = useState<ModuleRoom | null>(null)
  const refresh = useRef<HTMLButtonElement>(null)
  // Programs come and go without the server saying so.
  useEffect(() => {
    const id = window.setInterval(() => { if (document.visibilityState === 'visible') reload() }, LOOK_AGAIN_MS)
    return () => window.clearInterval(id)
  }, [reload])
  return (
    <>
      <Back />
      <PageHead title={t('Running programs')} desc={t('Programs that modules have running on this server now. Each one is kept apart from the rest of the server.')}
        actions={<Button ref={refresh} icon={<IconRefresh />} onClick={reload}>{t('Refresh')}</Button>} />
      {!value ? (failed ? <LoadFailed what={t('Running programs')} why={why(failed)} retry={reload} /> : <Spinner />) : (
        <>
          {!value.available && (
            <Section title={t('Modules can’t run programs here')} desc={t('This server can’t keep a program apart from the rest, so it starts none.')}>
              {!!value.missing.length && <ul>{value.missing.map((m) => <li key={m}>{m}</li>)}</ul>}
            </Section>
          )}
          {value.available && !value.rooms.length && <EmptyState title={t('No programs are running')} />}
          {!!value.rooms.length && (
            <Section>
              {value.rooms.map((r) => (
                <Row key={r.id} label={<span><bdi>{r.moduleName}</bdi> · <bdi>{r.room}</bdi></span>}
                  desc={<><bdi>{r.why}</bdi><br />{list([t('Since {time}', { time: date(r.since, { dateStyle: 'medium', timeStyle: 'short' }) }),
                    t('at most {time}', { time: spanText(r.seconds) }), t('up to {n} MB of memory', { n: r.memoryMb }), ...(r.gpu ? [t('uses the graphics card')] : [])])}</>}>
                  <Button aria-label={t('End {name}', { name: r.moduleName + ' · ' + r.room })} onClick={() => setEnding(r)}>{t('End program')}</Button>
                </Row>
              ))}
            </Section>
          )}
        </>
      )}
      {ending && <EndDialog room={ending} close={() => setEnding(null)} ended={() => {
        setEnding(null)
        reload()
        // The button that opened this goes with its row.
        requestAnimationFrame(() => refresh.current?.focus())
      }} />}
    </>
  )
}

function EndDialog({ room, close, ended }: { room: ModuleRoom; close: () => void; ended: () => void }) {
  const { http } = useSession()
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState('')
  const go = async () => {
    setBusy(true)
    setFailure('')
    try { await endModuleRoom(http, room.id); ended() } catch (e) {
      // It ended by itself in the meantime.
      if (e instanceof Failed && e.status === 404) { ended(); return }
      setFailure(why(e))
      setBusy(false)
    }
  }
  return (
    <Dialog title={t('End this program?')} description={t('What {module} is doing with it stops, and unfinished work may be lost. The module may start it again.', { module: room.moduleName })} onClose={close}
      actions={<><Button variant="ghost" onClick={close}>{t('Cancel')}</Button><Button variant="danger" busy={busy} onClick={() => void go()}>{t('End program')}</Button></>}>
      {failure && <div className="error" role="alert">{failure}</div>}
    </Dialog>
  )
}
