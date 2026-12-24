// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What stands while a page is on its way: the shape of what comes (sdui.css), so nothing jumps when it arrives.

import { t } from '../../i18n'

const row = () => <div className="sdui-skeleton-row">{Array.from({ length: 10 }, (_, i) => <i key={i} className="skel" />)}</div>
const line = () => <i className="skel sdui-skeleton-line" />

export function PageSkeleton({ page }: { page: string }) {
  return (
    <div className="sdui-skeleton" role="status" aria-label={t('Loading')}>
      {page === 'detail' ? <div className="sdui-skeleton-title"><i className="skel" /><div>{line()}{line()}{line()}</div></div>
        : page === 'search' ? <i className="skel sdui-skeleton-box" />
          : page === 'home' ? <i className="skel sdui-skeleton-hero" /> : null}
      {line()}{row()}{page === 'detail' ? null : <>{line()}{row()}</>}
    </div>
  )
}
