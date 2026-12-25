// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Several names in one line, each kept apart from the others' writing direction.
import { Fragment, type ReactNode } from 'react'

export const names = (parts: (string | undefined | null | false)[]): ReactNode =>
  parts.filter(Boolean).map((part, i) => <Fragment key={i}>{i > 0 && ' · '}<bdi>{part}</bdi></Fragment>)
