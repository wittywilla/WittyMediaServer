// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// web/tests/credits: the SDUI Credits section drawn by React from the server's conformance fixtures
// (pkg/sdui/conformance/fixtures), as a film's page and a show's page draw it. Nothing else is needed.
import { spawnSync } from 'node:child_process'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { build } from 'vite'
import react from '@vitejs/plugin-react'

const here = dirname(fileURLToPath(import.meta.url))
const entry = join(here, '../tests/credits/credits.test.tsx')
const shim = join(here, '../tests/credits/react-shim.ts')
const real = join(here, '../node_modules/react/index.js')
// Vite names files with forward slashes, Windows' paths have back slashes.
const slash = (p) => p.replaceAll('\\', '/')
// The app's own files get React with a server snapshot for every store (react-shim.ts); the shim gets React itself.
const shimReact = { name: 'react-shim', enforce: 'pre', resolveId: (src, importer) => {
  if (src === 'react-real') return slash(real)
  if (src === 'react' && importer && slash(importer) !== slash(shim) && !slash(importer).includes('/node_modules/')) return slash(shim)
  return null
} }

const dir = mkdtempSync(join(tmpdir(), 'test-credits-'))
await build({
  configFile: false, logLevel: 'error', publicDir: false,
  plugins: [shimReact, react()],
  ssr: { noExternal: true },
  build: { ssr: entry, outDir: dir, rollupOptions: { output: { entryFileNames: 'credits.test.mjs' } } },
})
// The test reads the fixtures beside the server's code; it is run from its own folder.
const r = spawnSync(process.execPath, ['--test', '--test-timeout=30000', join(dir, 'credits.test.mjs')], { stdio: 'inherit', env: { ...process.env, WMS_FIXTURES: join(here, '../../pkg/sdui/conformance/fixtures') } })
rmSync(dir, { recursive: true, force: true })
process.exit(r.status === 0 ? 0 : 1)
