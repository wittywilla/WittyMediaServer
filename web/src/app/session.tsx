// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { deleteSession, getMe, getMySecurity, getServer, keepInBrowser, type Account, type ServerInfo, type SignedIn } from './api/client.generated'
import { connect, Failed, onHeld, type Held, type Http } from './api/http'
import { loadRegion, setHouseRegion } from './language/kept'
import { chosenLanguage, language, setLanguage, startingLanguage } from '../i18n'
import { askForPassword } from './Confirm'
import { stopEvents } from './events'
import { forgetKeptFor } from './kept/flag'

type Session = {
  /** Makes the calls. The sign-in goes along by itself, in a cookie. */
  http: Http
  server: ServerInfo
  /** Who's signed in, if anyone is. */
  me: Account | null
  /** Set while the server lets them do nothing but see to two-step sign-in (TwoFactorGate). */
  held: Held | null
  /** Keeps a sign-in that was just made: the token goes into a cookie, and is then forgotten. */
  keep: (signedIn: SignedIn) => Promise<void>
  signOut: () => Promise<void>
  /** Reads the server and the account again, after something about them changed. */
  refresh: () => Promise<void>
}

const Context = createContext<Session | null>(null)
/** For what is also drawn where there may be no session. */
export const SessionContext = Context

export function useSession(): Session {
  const session = useContext(Context)
  if (!session) throw new Error('useSession is for what SessionProvider draws')
  return session
}

/** For pages that only someone signed in sees. */
export function useMe(): Account {
  const { me } = useSession()
  if (!me) throw new Error('useMe is for pages of someone signed in')
  return me
}

function kept<T>(was: T | undefined, now: T): T { return was && JSON.stringify(was) === JSON.stringify(now) ? was : now }

const ANSWER_MS = 20_000

type State = { server: ServerInfo; me: Account | null; held: Held | null }
// What was last heard. A new language draws the whole app again (main.tsx): it starts from this, not from a blank page.
let heard: State | null = null

/** Asks the server who it is and who this is, then draws the app. `waiting` is drawn until then, or when it can't be. */
export function SessionProvider({ children, waiting }: { children: ReactNode; waiting: (failed: unknown, retry: () => void) => ReactNode }) {
  const [state, setState] = useState<State | null>(heard)
  useEffect(() => { heard = state }, [state])
  const [failed, setFailed] = useState<unknown>(null)
  // Whether someone was signed in: being told otherwise is news only then.
  const signedIn = useRef(!!heard?.me)
  const http = useMemo(() => connect({
    language,
    signedOut: () => {
      if (!signedIn.current) return
      signedIn.current = false
      stopEvents()
      setState((s) => s && { ...s, me: null, held: null })
    },
    confirm: askForPassword,
  }), [])

  useEffect(() => {
    onHeld((held) => {
      // Before anyone is signed in, the sign-in page says it itself.
      if (!signedIn.current) return
      stopEvents()
      setState((s) => s && { ...s, held })
    })
    return () => onHeld(undefined)
  }, [])

  const refresh = useCallback(async () => {
    // On a network that answers nothing, requests that never end would fill the browser's few connections, and hold the app
    // up once there is an answer again.
    const limit = AbortSignal.timeout(ANSWER_MS)
    const server = await getServer(http, { signal: limit }).catch((e) => { throw limit.aborted ? new Failed('unreachable', 0, '') : e })
    // Only someone signed in is told the version. Someone the server holds back for two-step sign-in isn't told either,
    // so without one it is still asked who this is: refused as signed out, there is nobody.
    let me: Account | null
    let held: Held | null = null
    if (server.version !== undefined) me = await getMe(http)
    else {
      me = await getMe(http).catch((e) => { if (e instanceof Failed && e.status === 401) return null; throw e })
      // Fails closed: unless the server says setting it up is what's wanted, only signing out is offered.
      if (me) held = (await getMySecurity(http)).setupNeeded ? 'setup' : 'away'
    }
    signedIn.current = !!me
    setHouseRegion(server.region)
    // How this person writes dates and numbers. What can't be read now stays as this device has it.
    if (me && !held) await loadRegion(http, me.id, limit).catch(() => undefined)
    // What someone chose on this device comes first; else the server's usual language, else the device's own.
    await setLanguage(chosenLanguage() || server.uiLanguage || startingLanguage())
    // What is the same stays the same object: everything that is read for this account or server would be read again.
    setState((was) => {
      const now = { server: kept(was?.server, server), me: kept(was?.me, me), held }
      return was && was.server === now.server && was.me === now.me && was.held === held ? was : now
    })
  }, [http])
  // What failed stays said until the next answer.
  const load = useCallback(() => { refresh().then(() => setFailed(null), (e) => setFailed(e)) }, [refresh])
  useEffect(load, [load])

  const keep = useCallback(async (made: SignedIn) => {
    await keepInBrowser(connect({ token: made.token }))
    await refresh()
  }, [refresh])
  const signOut = useCallback(async () => {
    await deleteSession(http, 'current')
    signedIn.current = false
    stopEvents()
    setState((s) => s && { ...s, me: null, held: null })
  }, [http])

  // Nobody is signed in: what someone kept on this device isn't shown while the server can't be reached.
  const nobody = !!state && !state.me
  useEffect(() => { if (nobody) forgetKeptFor() }, [nobody])

  const value = useMemo(() => state && { http, ...state, keep, signOut, refresh }, [http, state, keep, signOut, refresh])
  return value ? <Context.Provider value={value}>{children}</Context.Provider> : waiting(failed, load)
}
