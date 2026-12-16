// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { useCallback, useEffect, useRef, useState } from 'react'
import { Failed } from './api/http'
import { why } from './words'

/** The field of a form that the server found wrong: its `/name` is the form's `name`. */
export const wrongField = (e: unknown): string | undefined => (e instanceof Failed && e.field ? e.field.split('/').filter(Boolean)[0] : undefined)

/** Moves focus to the first field marked wrong, once the page has drawn the marks. */
export function focusInvalid(root: ParentNode | null) {
  requestAnimationFrame(() => root?.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus())
}

/**
 * Runs `load` now and again when told to (a list that changed somewhere else), at most twice a second: a task reports its
 * progress many times, and drawing each would only cost the page. The result of an older ask never replaces a newer one.
 */
export function useReload<T>(load: () => Promise<T>) {
  const [value, setValue] = useState<T | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  const latest = useRef(load)
  latest.current = load
  const asked = useRef(0)
  const timer = useRef(0)
  const last = useRef(0)
  const live = useRef(true)

  const now = useCallback(() => {
    const mine = ++asked.current
    last.current = Date.now()
    latest.current().then(
      (v) => { if (mine === asked.current && live.current) { setValue(v); setFailed(null) } },
      (e) => { if (mine === asked.current && live.current) setFailed(e) },
    )
  }, [])
  const reload = useCallback(() => {
    const wait = 500 - (Date.now() - last.current)
    window.clearTimeout(timer.current)
    if (wait <= 0) now(); else timer.current = window.setTimeout(now, wait)
  }, [now])
  useEffect(() => {
    live.current = true
    now()
    return () => { live.current = false; window.clearTimeout(timer.current) }
  }, [now])
  return { value, failed, reload, set: setValue }
}

/**
 * What a form that asks the server for something needs: the reasons beside its fields, one for the form as a whole, whether
 * it is waiting, and focus on the first field that is wrong. `check` takes what the form found wrong itself; `send` runs
 * the call, and shows a refusal that names one of `fields` beside it, and any other on the form.
 */
export function useFormState<K extends string>() {
  const form = useRef<HTMLFormElement>(null)
  const [problems, setProblems] = useState<Partial<Record<K, string>>>({})
  const [failure, setFailure] = useState('')
  const [busy, setBusy] = useState(false)
  const check = (found: Partial<Record<K, string>>) => {
    setFailure('')
    setProblems(found)
    const wrong = Object.keys(found).length > 0
    if (wrong) focusInvalid(form.current)
    return !wrong
  }
  const send = async (fields: K[], run: () => Promise<void>, own?: (e: unknown) => Partial<Record<K, string>> | undefined) => {
    setBusy(true)
    try {
      await run()
    } catch (e) {
      const field = wrongField(e) as K | undefined
      const mine = own?.(e)
      if (mine) setProblems(mine)
      else if (field && fields.includes(field)) setProblems({ [field]: why(e) } as Partial<Record<K, string>>)
      else setFailure(why(e))
      focusInvalid(form.current)
    } finally {
      setBusy(false)
    }
  }
  return { form, problems, failure, busy, check, send }
}
