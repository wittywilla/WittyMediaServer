// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { deleteSession, getMe, getServer, keepInBrowser, type Account, type ServerInfo, type SignedIn } from './api/client.generated'
import { connect, type Http } from './api/http'
import { language, setLanguage } from '../i18n'
import { browserUiLanguage } from '../languages'
import { askForPassword } from './Confirm'
import { stopEvents } from './events'

type Session = {
  /** Makes the calls. The sign-in goes along by itself, in a cookie. */
  http: Http
  server: ServerInfo
  /** Who's signed in, if anyone is. */
  me: Account | null
  /** Keeps a sign-in that was just made: the token goes into a cookie, and is then forgotten. */
  keep: (signedIn: SignedIn) => Promise<void>
  signOut: () => Promise<void>
  /** Reads the server and the account again, after something about them changed. */
  refresh: () => Promise<void>
}

const Context = createContext<Session | null>(null)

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

/** Asks the server who it is and who this is, then draws the app. `waiting` is drawn until then, or when it can't be. */
export function SessionProvider({ children, waiting }: { children: ReactNode; waiting: (failed: unknown, retry: () => void) => ReactNode }) {
  const [state, setState] = useState<{ server: ServerInfo; me: Account | null } | null>(null)
  const [failed, setFailed] = useState<unknown>(null)
  // Whether someone was signed in: being told otherwise is news only then.
  const signedIn = useRef(false)
  const http = useMemo(() => connect({
    language,
    signedOut: () => {
      if (!signedIn.current) return
      signedIn.current = false
      stopEvents()
      setState((s) => s && { ...s, me: null })
    },
    confirm: askForPassword,
  }), [])

  const refresh = useCallback(async () => {
    const server = await getServer(http)
    // Only someone signed in is told the version, so there's no need to ask who this is and be refused.
    const me = server.version === undefined ? null : await getMe(http)
    signedIn.current = !!me
    // The language the server is set to is everyone's, before signing in too; with none chosen, each browser has its own.
    await setLanguage(server.uiLanguage || browserUiLanguage())
    setState({ server, me })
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
    setState((s) => s && { ...s, me: null })
  }, [http])

  const value = useMemo(() => state && { http, ...state, keep, signOut, refresh }, [http, state, keep, signOut, refresh])
  return value ? <Context.Provider value={value}>{children}</Context.Provider> : waiting(failed, load)
}
