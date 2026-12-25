// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The shared way every editor keeps unsaved work. Give it what is being edited once it has loaded and whether that
// differs from what is saved. While `found` is set, show <DraftOffer> instead of the editor. Closing loses nothing
// while `kept` is true: ask before closing only when it is false.

import { useEffect, useState } from 'react'
import { useMe } from '../session'
import { draftKey, dropDraft, readDraft, writeDraft, type Draft } from './draft'

export function useDraft<T>(what: string, value: T | null, dirty: boolean) {
  const me = useMe()
  const key = draftKey(String(me?.id ?? ''), what)
  const [found, setFound] = useState<Draft<T> | null>(() => readDraft<T>(window.localStorage, key, Date.now()))
  const [failed, setFailed] = useState(false)
  const json = value === null ? null : JSON.stringify(value)
  useEffect(() => {
    // Nothing is touched before it has loaded, or while an earlier draft waits for an answer.
    if (json === null || found) return
    if (dirty) setFailed(!writeDraft(window.localStorage, key, JSON.parse(json) as T, Date.now()))
    else { dropDraft(window.localStorage, key); setFailed(false) }
  }, [key, json, dirty, found])
  const kept = !failed
  // Leaving the page is only held up when the work could not be kept.
  useEffect(() => {
    if (!dirty || kept) return
    const stay = (e: BeforeUnloadEvent) => e.preventDefault()
    window.addEventListener('beforeunload', stay)
    return () => window.removeEventListener('beforeunload', stay)
  }, [dirty, kept])
  return {
    found,
    kept,
    /** The draft has been taken into the editor. */
    resume: () => setFound(null),
    discard: () => { dropDraft(window.localStorage, key); setFound(null) },
  }
}
