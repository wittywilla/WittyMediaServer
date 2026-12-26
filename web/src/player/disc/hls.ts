// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Plays a session's stream in a <video> with hls.js, or natively where the browser does HLS itself (Safari). The
// stream's token says which stream it is: the same token asks for nothing new, so the caller seeks instead.
import Hls from 'hls.js'
import { useEffect, useRef } from 'react'
import { t } from '../../i18n'

type Options = {
  /** Where the stream should start, in seconds, so the first picture shown is the right one. */
  startAt?: () => number | null | undefined
  onReady?: () => void
  onError?: (message: string, status?: number) => void
}

/** Whether this browser takes HLS through Media Source (hls.js) rather than natively. */
export const usesHlsJs = () => Hls.isSupported()

export function useSource(video: React.RefObject<HTMLMediaElement | null>, url: string | null, token: string | null, options: Options = {}) {
  const opts = useRef(options)
  opts.current = options
  // A piece was refused or cut off and none has arrived since: what the picture does meanwhile is no end.
  const missing = useRef(false)
  useEffect(() => {
    missing.current = false
    const v = video.current
    if (!v || !url) return
    let destroyed = false, stop = () => {}
    if (Hls.isSupported()) {
      // Where to load from is read when loading begins, and the first piece asked for is the one there: a piece asked
      // for only to be left behind is cut off by the server.
      const from = () => { const s = opts.current.startAt?.(); return s != null && s > 0.5 ? s : -1 }
      let first = -1
      const hls = new Hls({
        xhrSetup: (xhr) => { xhr.withCredentials = true },
        backBufferLength: 30, fragLoadingTimeOut: 60000, manifestLoadingTimeOut: 20000, fragLoadingMaxRetry: 6, levelLoadingMaxRetry: 6,
        autoStartLoad: false, lowLatencyMode: false,
      })
      hls.loadSource(url)
      hls.attachMedia(v)
      hls.on(Hls.Events.MANIFEST_PARSED, () => {
        if (destroyed) return
        first = from()
        hls.startLoad(first)
        opts.current.onReady?.()
      })
      // A stream the server no longer has (it restarted) would be retried for ever behind a spinner; a busy server is worth waiting for.
      let gone = 0, mediaErrors = 0
      // A server that is busy as the stream begins (the clip before this one is only just being let go of) turns the
      // first piece away. hls.js then asks again while the stream's opening part is still on its way, cuts that off and
      // waits for ever, so until a piece has come it is started afresh here instead.
      let begun = false, tries = 0
      let again: ReturnType<typeof setTimeout> | undefined
      stop = () => clearTimeout(again)
      hls.on(Hls.Events.FRAG_LOADED, (_e, data) => { gone = 0; missing.current = false; if (data.frag.sn !== 'initSegment') begun = true })
      hls.on(Hls.Events.ERROR, (_e, data) => {
        if (data.type === Hls.ErrorTypes.NETWORK_ERROR) missing.current = true
        const code = data.response?.code ?? 0
        if (!data.fatal && !begun && data.frag && data.type === Hls.ErrorTypes.NETWORK_ERROR && (code < 400 || code >= 500)) {
          clearTimeout(again)
          hls.stopLoad()
          again = setTimeout(() => hls.startLoad(first), Math.min(5000, 500 * 2 ** tries++))
          return
        }
        if (!data.fatal) return
        if (data.type === Hls.ErrorTypes.NETWORK_ERROR) {
          if (data.response?.code === 404 && ++gone >= 2) opts.current.onError?.(t('The stream has ended on the server. Start playback again.'), 404)
          // Refused is refused: asking again for ever would sit behind a spinner.
          else if (data.response?.code === 401 || data.response?.code === 403) opts.current.onError?.('', data.response.code)
          else hls.startLoad(v.readyState === 0 ? first : -1)
        } else if (data.type === Hls.ErrorTypes.MEDIA_ERROR && ++mediaErrors <= 2) hls.recoverMediaError()
        else opts.current.onError?.(data.details || t('Playback failed'))
      })
      return () => { destroyed = true; stop(); hls.destroy() }
    }
    v.src = url
    const ready = () => opts.current.onReady?.()
    v.addEventListener('loadedmetadata', ready)
    return () => { destroyed = true; v.removeEventListener('loadedmetadata', ready); v.removeAttribute('src'); v.load() }
    // The token, not only the address, says it is a new stream.
  }, [url, token, video])
  return missing
}
