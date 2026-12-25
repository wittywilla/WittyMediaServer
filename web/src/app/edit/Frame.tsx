// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// An editor is a dialog of its own, or one part of the title's editor (TitleFile.tsx), which has the dialog already.

import { createContext, useContext, useEffect, type MutableRefObject, type ReactNode } from 'react'
import { Dialog } from '../../ui/Overlay'

/** Set inside the title's editor: where a part leaves its way of closing, which may ask first. */
export const InEditor = createContext<MutableRefObject<(() => void) | null> | null>(null)

type Props = { title: ReactNode; description?: ReactNode; onClose: () => void; actions?: ReactNode; size?: 'md' | 'wide'; className?: string; children: ReactNode }

export function Frame(props: Props) {
  const editor = useContext(InEditor)
  const { onClose } = props
  useEffect(() => {
    if (!editor) return
    editor.current = onClose
    return () => { editor.current = null }
  })
  if (!editor) return <Dialog {...props} />
  return (
    <div className={'tf-body' + (props.className ? ' ' + props.className : '')}>
      {props.children}
      {props.actions && <div className="actions">{props.actions}</div>}
    </div>
  )
}
