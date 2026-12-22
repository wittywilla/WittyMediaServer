// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The web app on the Rust server's API (docs/plans/RUST-SERVER.md). `npm run build:app` writes web/dist-app, which
// becomes part of the server's program (crates/wms-web). `npm run dev:app` serves it against a server of your own:
//   WMS_API=http://127.0.0.1:9890 npm run dev:app
import { cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { gzipSync } from 'node:zlib'
import { defineConfig, type Plugin } from 'vite'
import react from '@vitejs/plugin-react'
import { walk } from './scripts/app-files.mjs'
import { keysIn } from './src/i18n/extract.ts'

const here = path.dirname(fileURLToPath(import.meta.url))

// What of web/public goes into the build: add a new file or folder here, or the built app doesn't have it.
const PUBLIC = ['apple-touch-icon.png', 'favicon.ico', 'fonts', 'help-images', 'icon-192.png', 'icon-512.png', 'icon-maskable-512.png', 'icon.svg', 'manifest.webmanifest']

function finish(): Plugin {
  // Where this build goes: dist-app, unless --outDir says elsewhere (scripts/bundle-budget.mjs).
  let out = ''
  return {
    name: 'finish',
    apply: 'build',
    configResolved(config) { out = path.resolve(config.root, config.build.outDir) },
    closeBundle() {
      for (const name of PUBLIC) cpSync(path.join(here, 'public', name), path.join(out, name), { recursive: true })
      // This runs once for each bundle the build closes (a worklet makes a second): by then the assets may already be
      // their compressed copies, which count.
      // Every file the page names (a preload, an icon, the manifest, a script) must be in what the server sends: a
      // missing one is a 404 and an error on every page load.
      const page = readFileSync(path.join(out, 'index.html'), 'utf8')
      const missing = [...page.matchAll(/\b(?:href|src)="(\/[^"/][^"]*)"/g)].map((m) => m[1].split(/[?#]/)[0]).filter((p) => !existsSync(path.join(out, p)) && !existsSync(path.join(out, p) + '.gz'))
      if (missing.length) throw new Error(`app/index.html names files the build doesn't have: ${missing.join(', ')}`)
      // What every module's view may load from /api/kit/ (docs/plans/VIEW-HOST.md).
      const kit = path.join(out, 'kit')
      mkdirSync(kit, { recursive: true })
      writeFileSync(path.join(kit, 'hls.js.gz'), gzipSync(readFileSync(path.join(here, 'node_modules/hls.js/dist/hls.min.js')), { level: 9 }))
      // Only the compressed copy is kept: the server sends it as it is (the frame's wasm too, once it's built in).
      const assets = path.join(out, 'assets')
      mkdirSync(assets, { recursive: true })
      for (const name of readdirSync(assets).filter((n) => /\.(js|css|wasm)$/.test(n))) {
        const file = path.join(assets, name)
        writeFileSync(file + '.gz', gzipSync(readFileSync(file), { level: 9 }))
        rmSync(file)
      }
    },
  }
}

// The visualizer module's web part, built from the commit web/visualizer.json pins (scripts/visualizer.mjs).
const VISUALIZER = path.join(here, '.cache/wittyvisualizer')

// The catalogues are the old app's: some 9000 messages in 24 languages, 35 files each. This app gets one file for each
// language, with the messages its own files have.
function words(): Plugin {
  const locales = path.join(here, 'src/i18n/locales')
  let used = new Set<string>()
  return {
    name: 'words',
    apply: 'build',
    enforce: 'pre',
    buildStart() {
      used = new Set([...walk(path.join(here, 'src/app/main.tsx')).keys()].filter((f) => /\.tsx?$/.test(f)).flatMap((f) => keysIn(readFileSync(f, 'utf8'))))
      // The visualizer draws its own controls with the app's translations: every English text it can show.
      const list = path.join(VISUALIZER, 'dist/words.json')
      if (existsSync(list)) for (const text of JSON.parse(readFileSync(list, 'utf8')) as string[]) used.add(text)
      else this.warn('the visualizer lists no words (dist/words.json): its texts stay English')
    },
    transform(code, id) {
      if (path.relative(here, id.split('?')[0]).split(path.sep).join('/') !== 'src/i18n/index.ts') return
      const all = "'./locales/*/*.json'"
      if (!code.includes(all)) throw new Error(`src/i18n/index.ts no longer loads ${all}: vite.app.config.ts has to follow`)
      return { code: code.replace(all, "'./locales/*/server.json'"), map: null }
    },
    load(id) {
      const file = path.relative(locales, id.split('?')[0]).split(path.sep)
      if (file.length !== 2 || file[1] !== 'server.json' || file[0] === '..') return
      const folder = path.join(locales, file[0])
      const every = Object.assign({}, ...readdirSync(folder).sort().map((f) => JSON.parse(readFileSync(path.join(folder, f), 'utf8'))))
      return JSON.stringify(Object.fromEntries(Object.entries(every).filter(([key]) => used.has(key))))
    },
  }
}

export default defineConfig(({ command }) => ({
  root: path.join(here, 'app'),
  publicDir: command === 'build' ? false : path.join(here, 'public'),
  // The entry is left out of React's hot refresh when serving: the refresh code makes a module import itself by its
  // /@fs/ address, and the page asks for the entry by another (/src/…), so main.tsx ran twice and made two roots in one
  // element. A change to main.tsx loads the page again. The build has no refresh.
  plugins: [words(), react({ exclude: [/\/node_modules\//, /\/src\/app\/main\.tsx$/] }), finish()],
  build: { outDir: path.join(here, 'dist-app'), emptyOutDir: true, target: ['es2020', 'edge88', 'firefox78', 'chrome87', 'safari14'] },
  resolve: {
    alias: [
      { find: '@wittywilla/wittyvisualizer', replacement: path.join(VISUALIZER, 'web/dist/index.js') },
      // The page names ../src/app/main.tsx, outside the dev server's root (app/): the browser asks for /src/…, which is
      // here. Only when serving; the build follows the path in the page itself.
      ...(command === 'serve' ? [{ find: /^\/src\//, replacement: path.join(here, 'src') + '/' }] : []),
    ],
  },
  server: {
    port: 5174,
    fs: { allow: [here] },
    // The page's own address is passed on, as the server compares it with the request's before it trusts the cookie.
    proxy: { '/api': { target: process.env.WMS_API || 'http://127.0.0.1:9890', changeOrigin: false } },
  },
}))
