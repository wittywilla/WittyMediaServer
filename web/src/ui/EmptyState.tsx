// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import type { ReactNode } from 'react'
import { IconFilm } from '../icons'

export function EmptyState({ title, text, action, icon = <IconFilm /> }: { title: string; text?: ReactNode; action?: ReactNode; icon?: ReactNode }) {
  return (
    <div className="empty">
      <span className="empty-ic" aria-hidden="true">{icon}</span>
      <h2 className="empty-title">{title}</h2>
      {text && <p>{text}</p>}
      {action}
    </div>
  )
}
