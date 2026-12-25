// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The web app on the Rust server's API (docs/plans/RUST-SERVER.md). `npm run build:app` writes web/dist-app, which
// becomes part of the server's program (crates/wms-web). `npm run dev:app` serves it against a server of your own:
//   WMS_API=http://127.0.0.1:9890 npm run dev:app
import { execFileSync } from 'node:child_process'
import { cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { gzipSync } from 'node:zlib'
import { defineConfig, type Plugin } from 'vite'
import react from '@vitejs/plugin-react'
import { forHelp } from '../scripts/changelog.mjs'
import { sourceHash as voiceHash } from '../scripts/voice-wasm.mjs'
import { languages } from './scripts/vite-languages.mjs'
import { walk } from './scripts/app-files.mjs'
import { keysIn } from './src/i18n/extract.ts'

const here = path.dirname(fileURLToPath(import.meta.url))

// What of web/public goes into the build: add a new file or folder here, or the built app doesn't have it.
const PUBLIC = ['apple-touch-icon.png', 'favicon.ico', 'fonts', 'help-images', 'icon-192.png', 'icon-512.png', 'icon-maskable-512.png', 'icon.svg', 'manifest.webmanifest', 'ruffle', 'sw.js']

function finish(): Plugin {
  // Where this build goes: dist-app, unless --outDir says elsewhere (scripts/bundle-budget.mjs).
  let out = ''
  return {
    name: 'finish',
    apply: 'build',
    configResolved(config) { out = path.resolve(config.root, config.build.outDir) },
    closeBundle(failed) {
      // A build that failed closes its bundle too: an error from here would hide the one that stopped it.
      if (failed || !existsSync(path.join(out, 'index.html'))) return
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
      // Ruffle, the Flash player, served by us beside its frame page (public/ruffle): its script, its WebAssembly and
      // its licences. Kept compressed only, like the assets.
      const ruffle = path.join(here, 'node_modules/@ruffle-rs/ruffle')
      for (const name of readdirSync(ruffle).filter((n) => /^ruffle\.js$|\.wasm$|^LICENSE/.test(n))) {
        cpSync(path.join(ruffle, name), path.join(out, 'ruffle', name.startsWith('LICENSE') ? name + '.txt' : name))
      }
      for (const name of readdirSync(path.join(out, 'ruffle')).filter((n) => /\.(js|wasm)$/.test(n))) {
        const file = path.join(out, 'ruffle', name)
        writeFileSync(file + '.gz', gzipSync(readFileSync(file), { level: 9 }))
        rmSync(file)
      }
      // Only the compressed copy is kept: the server sends it as it is (the frame's wasm too, once it's built in).
      // What this app was built from, for whoever puts it into a server or looks at a running one: the commit, the
      // web folder's own tree (the same for every commit that didn't touch web/), and the two pins. WITTY_WEB_COMMIT
      // and WITTY_WEB_TREE say it where the build has no git (a container).
      writeFileSync(path.join(out, 'build.json'), JSON.stringify({
        commit: process.env.WITTY_WEB_COMMIT || git('rev-parse', 'HEAD') || 'unknown',
        tree: process.env.WITTY_WEB_TREE || git('rev-parse', 'HEAD:web') || 'unknown',
        changed: git('status', '--porcelain', '--', '.') !== '',
        frame: pinOf('sdui-sdk.json'),
        visualizer: pinOf('visualizer.json'),
      }) + '\n')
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

// What a part built outside this build was built from (the stamp its own script leaves beside it), or '' without one.
const stampOf = (file: string) => { try { return readFileSync(file, 'utf8').trim() } catch { return '' } }
const pinOf = (file: string) => String(JSON.parse(readFileSync(path.join(here, file), 'utf8')).commit)
const git = (...argv: string[]) => { try { return execFileSync('git', ['-C', here, ...argv], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim() } catch { return '' } }

// The frame, the visualizer and voice removal are built before this build, by their own scripts: the first two from the
// commits web/sdui-sdk.json and web/visualizer.json pin, the third from crates/witty-voice here. `npm run build:app`
// runs those scripts first; `vite build` on its own doesn't, and would put whatever copy lies in the folder into the
// app without a word. So the build stops when a copy is missing or from other sources, and says what to run. The dev
// server only warns: pages without that part still work.
export function pinned(): Plugin {
  const parts = [
    { what: 'the frame (src/sdui/frame/pkg)', pin: pinOf('sdui-sdk.json'), stamps: [path.join(here, 'src/sdui/frame/pkg/.rev')], files: ['src/sdui/frame/pkg/witty_screens.js', 'src/sdui/frame/pkg/witty_screens_bg.wasm'], run: 'node scripts/frame-wasm.mjs' },
    { what: 'the visualizer (.cache/wittyvisualizer)', pin: pinOf('visualizer.json'), stamps: [path.join(VISUALIZER, 'web/wasm/.commit'), path.join(VISUALIZER, 'web/dist/.commit')], files: ['.cache/wittyvisualizer/web/wasm/witty_visualizer_bg.wasm', '.cache/wittyvisualizer/web/dist/index.js'], run: 'node scripts/visualizer.mjs' },
    { what: 'voice removal (.cache/wittyvoice)', pin: voiceHash(), stamps: [path.join(here, '.cache/wittyvoice/witty_voice.hash')], files: ['.cache/wittyvoice/witty_voice.wasm'], run: 'node ../scripts/voice-wasm.mjs', now: 'the sources are' },
  ]
  const wrong = () => parts.flatMap((p) => {
    const lost = p.files.filter((f) => !existsSync(path.join(here, f)))
    if (lost.length) return [`${p.what} is not built (${lost.join(', ')} missing): run \`${p.run}\` in web/, or \`npm run build:app\`.`]
    const from = p.stamps.map(stampOf).find((s) => s !== p.pin)
    return from === undefined ? [] : [`${p.what} was built from ${from ? from.slice(0, 9) : 'an unknown commit'}, and ${p.now ?? 'the pin is'} ${p.pin.slice(0, 9)}: run \`${p.run}\` in web/, or \`npm run build:app\`.`]
  })
  return {
    name: 'pinned',
    enforce: 'pre',
    // Before anything is bundled: an error later would be hidden by the ones that follow it.
    config(_, { command }) {
      const said = command === 'build' && !process.env.VITEST ? wrong() : []
      if (said.length) throw new Error(`web: nothing was built.\n${said.join('\n')}`)
    },
    configureServer(server) { for (const line of wrong()) server.config.logger.warn(`web: ${line}`) },
  }
}

// The catalogues are the old app's: some 9000 messages in 24 languages, 35 files each. This app gets one file for each
// language, with the messages its own files have.
export function words(entries: string[] = ['src/app/main.tsx']): Plugin {
  const locales = path.join(here, 'src/i18n/locales')
  let used = new Set<string>()
  return {
    name: 'words',
    apply: 'build',
    enforce: 'pre',
    buildStart() {
      used = new Set(entries.flatMap((entry) => [...walk(path.join(here, entry)).keys()]).filter((f) => /\.tsx?$/.test(f)).flatMap((f) => keysIn(readFileSync(f, 'utf8'))))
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

// What the app takes to open and play what is kept on this device with no network (src/app/kept/shell.ts): the page's own
// scripts and styles, those of what is drawn then, and each language's words. Written as kept-files.json.
export function keptFiles(roots: string[] = ['src/app/main.tsx', 'src/app/kept/Unreachable.tsx', 'src/app/offlinePage.ts', 'src/app/language/Globe.tsx', 'src/app/language/Picker.tsx']): Plugin {
  return {
    name: 'kept-files',
    apply: 'build',
    enforce: 'post',
    generateBundle(_, bundle) {
      const chunks = Object.values(bundle).flatMap((c) => (c.type === 'chunk' ? [c] : []))
      const from = (id: string | null | undefined) => (id ? path.relative(here, id.split('?')[0]).split(path.sep).join('/') : '')
      const seen = new Set<string>(), files = new Set<string>()
      const add = (name: string) => {
        const c = bundle[name]
        if (seen.has(name) || c?.type !== 'chunk') return
        seen.add(name)
        files.add('/' + name)
        for (const css of (c as { viteMetadata?: { importedCss: Set<string> } }).viteMetadata?.importedCss ?? []) files.add('/' + css)
        c.imports.forEach(add)
      }
      const at = (root: string) => chunks.filter((c) => c.isEntry ? root === 'src/app/main.tsx' : from(c.facadeModuleId) === root)
      if (!at('src/app/kept/Unreachable.tsx').length) return
      for (const root of roots) at(root).forEach((c) => add(c.fileName))
      for (const c of chunks) if (from(c.facadeModuleId) === 'src/i18n/server-plurals.json') add(c.fileName)
      // TV mode's styles are fetched by their address.
      for (const a of Object.values(bundle)) if (a.type === 'asset' && a.names.includes('tv-mode.css')) files.add('/' + a.fileName)
      const words: Record<string, string> = {}
      for (const c of chunks) { const m = /^src\/i18n\/locales\/([^/]+)\/server\.json$/.exec(from(c.facadeModuleId)); if (m) words[m[1]] = '/' + c.fileName }
      this.emitFile({ type: 'asset', fileName: 'kept-files.json', source: JSON.stringify({ files: [...files], words }) })
    },
  }
}

// Help carries the changelog's newest releases only: the whole history is too big to send (bundle-budget.json).
export function changelog(): Plugin {
  return {
    name: 'changelog',
    apply: 'build',
    enforce: 'pre',
    load(id) {
      const [file, query] = id.split('?')
      if (path.basename(file) !== 'CHANGELOG.md' || !query?.includes('raw')) return
      return `export default ${JSON.stringify(forHelp(readFileSync(file, 'utf8')))}`
    },
  }
}

export default defineConfig(({ command }) => ({
  root: path.join(here, 'app'),
  publicDir: command === 'build' ? false : path.join(here, 'public'),
  // The entry is left out of React's hot refresh when serving: the refresh code makes a module import itself by its
  // /@fs/ address, and the page asks for the entry by another (/src/…), so main.tsx ran twice and made two roots in one
  // element. A change to main.tsx loads the page again. The build has no refresh.
  plugins: [pinned(), words(), languages(), changelog(), keptFiles(), react({ exclude: [/\/node_modules\//, /\/src\/app\/main\.tsx$/] }), finish()],
  build: {
    outDir: path.join(here, 'dist-app'), emptyOutDir: true, target: ['es2020', 'edge88', 'firefox78', 'chrome87', 'safari14'],
    // React and the router are files of their own: no one script is too big (bundle-budget.json), and they stay in the
    // browser's cache over updates that change only the app.
    rolldownOptions: { output: { codeSplitting: { groups: [
      { name: 'react', test: /[\\/]node_modules[\\/](react|react-dom|scheduler)[\\/]/, priority: 2 },
      { name: 'router', test: /[\\/]node_modules[\\/](react-router|react-router-dom)[\\/]/, priority: 1 },
      // What else the app needs to start is one file, not one for each part a later page shares with it.
      { name: 'start', tags: ['$initial'], priority: 0 },
    ] } } },
  },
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
