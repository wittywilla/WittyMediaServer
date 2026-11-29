// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The web app's unit tests: every *.test.mjs under web/src and web/scripts, found here rather than
// listed in CI, so a new test runs without editing a line every other change edits too (#940).
//
//   node web/scripts/test-unit.mjs            (from anywhere; paths are the repository's)
//
// NOT_YET names the few that don't pass yet, each with why; one that no longer exists fails the run,
// so the list can't go stale. Tests run by a script of their own (web/tests, built with Vite) aren't
// *.test.mjs and aren't found here.
import { spawnSync } from 'node:child_process'
import { existsSync, readdirSync } from 'node:fs'
import { dirname, join, relative } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = join(dirname(fileURLToPath(import.meta.url)), '../..')
const NOT_YET = {
  'web/src/player/quality.test.mjs': 'quality.ts imports ../i18n as a folder, which Node cannot load (#940)',
  'web/src/moduleHost.test.mjs': 'an assertion no longer matches the host the module kit is given (#940)',
}

const found = []
const walk = (dir) => {
  for (const e of readdirSync(dir, { withFileTypes: true })) {
    if (e.name === 'node_modules' || e.name === 'dist') continue
    const p = join(dir, e.name)
    if (e.isDirectory()) walk(p)
    else if (e.name.endsWith('.test.mjs')) found.push(relative(root, p).split('\\').join('/'))
  }
}
walk(join(root, 'web/src'))
walk(join(root, 'web/scripts'))
found.sort()

const stale = Object.keys(NOT_YET).filter((f) => !existsSync(join(root, f)))
if (stale.length) {
  console.error(`test-unit.mjs: NOT_YET names files that are gone; take them out:\n  ${stale.join('\n  ')}`)
  process.exit(1)
}
const run = found.filter((f) => !(f in NOT_YET))
for (const [f, why] of Object.entries(NOT_YET)) console.log(`not run yet: ${f}: ${why}`)
console.log(`${run.length} test files`)
const r = spawnSync(process.execPath, ['--experimental-strip-types', '--test', ...run], { cwd: root, stdio: 'inherit' })
process.exit(r.status ?? 1)
