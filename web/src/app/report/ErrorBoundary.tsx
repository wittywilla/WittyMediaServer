// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { Component, type ErrorInfo, type ReactNode } from 'react'
import { t } from '../../i18n'
import { Button } from '../../ui/Button'
import { StandaloneCard } from '../ui/parts'
import { Failed } from '../api/http'
import { report } from './start'

/** A page that fails to draw says so, notes it for the server's log, and offers a fresh start. */
export class ErrorBoundary extends Component<{ children: ReactNode }, { failed: boolean }> {
  state = { failed: false }
  static getDerivedStateFromError() { return { failed: true } }
  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error(error, info.componentStack)
    report({ kind: 'render', request: error instanceof Failed ? error.request : undefined, message: error.message, stack: `${error.stack ?? ''}\n${info.componentStack ?? ''}` })
  }
  render() {
    if (!this.state.failed) return this.props.children
    return (
      <StandaloneCard>
        <h1 role="alert">{t('Something went wrong')}</h1>
        <div className="sa-actions"><Button variant="primary" size="big" onClick={() => window.location.reload()}>{t('Try again')}</Button></div>
      </StandaloneCard>
    )
  }
}
