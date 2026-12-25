// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A grid's card where titles can be chosen. It only draws what is chosen: pressing, dragging and the keys are the
// app's (app/select), which also brings the styles.

import { createContext, useEffect, useRef, useSyncExternalStore, type HTMLAttributes, type ReactNode } from 'react'
import { t } from '../words'
import type { Picked, Selection } from '../selection'

export const PickContext = createContext<Selection | null>(null)

export function PickCell({ store, one, children, ...rest }: HTMLAttributes<HTMLDivElement> & { store: Selection; one: Picked; children: ReactNode }) {
  const state = useSyncExternalStore(store.subscribe, () => store.state(one.id))
  const box = useRef<HTMLDivElement | null>(null)
  const note = 'pick-' + one.id
  useEffect(() => {
    const card = box.current?.firstElementChild
    if (!state) return
    card?.setAttribute('aria-describedby', note)
    return () => card?.removeAttribute('aria-describedby')
  }, [state, note])
  return (
    <div {...rest} ref={box} data-pick={one.id} data-pick-state={state || undefined}>
      {children}
      {state > 0 && <>
        <i className="pick-mark" aria-hidden="true" />
        <span id={note} className="sr-only">{state === 2 ? t('Selected') : t('Not selected')}</span>
      </>}
    </div>
  )
}
