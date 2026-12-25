// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The website's Connect page (src/connect): the same web app, reaching a server from this browser. `npm run
// build:connect` writes web/dist-connect, plain static files for any web host that can send the headers in _headers.
import { cpSync, existsSync } from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { defineConfig, type Plugin } from 'vite'
import react from '@vitejs/plugin-react'
import { changelog, pinned, words } from './vite.app.config'
import { languages } from './scripts/vite-languages.mjs'

const here = path.dirname(fileURLToPath(import.meta.url))
const PUBLIC = ['apple-touch-icon.png', 'favicon.ico', 'fonts', 'help-images', 'icon-192.png', 'icon-512.png', 'icon-maskable-512.png', 'icon.svg', 'manifest.webmanifest']

function finish(): Plugin {
  let out = ''
  return {
    name: 'finish-connect',
    apply: 'build',
    configResolved(config) { out = path.resolve(config.root, config.build.outDir) },
    closeBundle(failed) {
      if (failed || !existsSync(path.join(out, 'index.html'))) return
      for (const name of PUBLIC) cpSync(path.join(here, 'public', name), path.join(out, name), { recursive: true })
      // This page's own worker, which carries the requests (not public/sw.js, the server's page's).
      cpSync(path.join(here, 'public-connect'), out, { recursive: true })
    },
  }
}

export default defineConfig(({ command }) => {
  if (command === 'build' && !existsSync(path.join(here, 'src/connect/pkg/wittyrelay_browser_bg.wasm'))) throw new Error('web: the browser’s half of the connection is not built: run `npm run build:connect` in web/.')
  return {
    root: path.join(here, 'connect'),
    publicDir: false,
    plugins: [pinned(), words(['src/app/main.tsx', 'src/connect/main.tsx']), changelog(), languages(), react({ exclude: [/\/node_modules\//, /\/src\/(app|connect)\/main\.tsx$/] }), finish()],
    build: { outDir: path.join(here, 'dist-connect'), emptyOutDir: true, target: ['es2022', 'chrome111', 'firefox115', 'safari16'], assetsInlineLimit: 0 },
    resolve: { alias: [{ find: '@wittywilla/wittyrelay-browser', replacement: path.join(here, 'src/connect/pkg/wittyrelay_browser.js') }, { find: '@wittywilla/wittyvisualizer', replacement: path.join(here, '.cache/wittyvisualizer/web/dist/index.js') }] },
  }
})
