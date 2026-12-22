// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A PDF's pages, drawn here from the book's file (a signed address). pdfjs is loaded only when a PDF is opened.

import { useEffect, useRef, useState } from 'react'
import workerUrl from 'pdfjs-dist/legacy/build/pdf.worker.min.mjs?url'
import type { PDFDocumentProxy } from 'pdfjs-dist'

export function usePdf(url: string | undefined): { doc: PDFDocumentProxy | null; failed: boolean } {
  const [state, setState] = useState<{ doc: PDFDocumentProxy | null; failed: boolean }>({ doc: null, failed: false })
  useEffect(() => {
    if (!url) return
    let gone = false
    let end: (() => void) | null = null
    void (async () => {
      try {
        const lib = await import('pdfjs-dist/legacy/build/pdf.mjs')
        lib.GlobalWorkerOptions.workerSrc = workerUrl
        const task = lib.getDocument({ url, wasmUrl: new URL(__PDF_ASSETS__ + 'wasm/', location.href).href, iccUrl: new URL(__PDF_ASSETS__ + 'iccs/', location.href).href })
        end = () => { void task.destroy() }
        if (gone) return end()
        const doc = await task.promise
        if (!gone) setState({ doc: doc as unknown as PDFDocumentProxy, failed: false })
      } catch {
        if (!gone) setState({ doc: null, failed: true })
      }
    })()
    return () => { gone = true; end?.() }
  }, [url])
  return state
}

export function PdfPage({ doc, n, label, fit, zoom }: { doc: PDFDocumentProxy; n: number; label: string; fit: 'width' | 'height'; zoom: number }) {
  const canvas = useRef<HTMLCanvasElement | null>(null)
  useEffect(() => {
    let gone = false
    let drawing: { cancel: () => void } | null = null
    void doc.getPage(n + 1).then((page) => {
      const el = canvas.current
      if (gone || !el) return
      const one = page.getViewport({ scale: 1 })
      const room = el.closest('.rd-pages')
      const scale = (fit === 'width' ? (room?.clientWidth ?? 800) / one.width : (room?.clientHeight ?? 800) / one.height) * (zoom / 100)
      const view = page.getViewport({ scale: scale * Math.min(2, window.devicePixelRatio || 1) })
      el.width = view.width
      el.height = view.height
      const task = page.render({ canvas: el, viewport: view })
      drawing = task
      task.promise.catch(() => { /* cancelled by a turn */ })
    })
    return () => { gone = true; drawing?.cancel() }
  }, [doc, n, fit, zoom])
  return <canvas ref={canvas} className="rd-img" role="img" aria-label={label} />
}
