// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// A store of made-up modules on this computer, for test-app.mjs: signed packages and a signed catalogue, as `witty pack`
// makes them, with keys made for this run. Its modules hold no program, so nothing of theirs ever runs.
import { createHash, generateKeyPairSync, sign } from 'node:crypto'
import { createServer } from 'node:http'
import { crc32 } from 'node:zlib'

const digest = (bytes) => createHash('sha256').update(bytes).digest('hex')

function key() {
  const { publicKey, privateKey } = generateKeyPairSync('ed25519')
  const shown = 'ed25519:' + Buffer.from(publicKey.export({ format: 'jwk' }).x, 'base64url').toString('base64')
  return { shown, line: (bytes) => `${shown} ${sign(null, bytes, privateKey).toString('base64')}\n` }
}

/** A zip of these files, stored as they are. */
function zip(files) {
  const parts = [], list = []
  let at = 0
  for (const [name, bytes] of files) {
    const n = Buffer.from(name), head = Buffer.alloc(30), entry = Buffer.alloc(46), crc = crc32(bytes)
    head.writeUInt32LE(0x04034b50, 0); head.writeUInt16LE(20, 4); head.writeUInt16LE(0x21, 12)
    head.writeUInt32LE(crc, 14); head.writeUInt32LE(bytes.length, 18); head.writeUInt32LE(bytes.length, 22); head.writeUInt16LE(n.length, 26)
    entry.writeUInt32LE(0x02014b50, 0); entry.writeUInt16LE(0x0314, 4); entry.writeUInt16LE(20, 6); entry.writeUInt16LE(0x21, 14)
    entry.writeUInt32LE(crc, 16); entry.writeUInt32LE(bytes.length, 20); entry.writeUInt32LE(bytes.length, 24); entry.writeUInt16LE(n.length, 28)
    entry.writeUInt32LE((0o100644 << 16) >>> 0, 38); entry.writeUInt32LE(at, 42)
    parts.push(head, n, bytes)
    list.push(entry, n)
    at += head.length + n.length + bytes.length
  }
  const all = Buffer.concat(list), end = Buffer.alloc(22)
  end.writeUInt32LE(0x06054b50, 0); end.writeUInt16LE(files.length, 8); end.writeUInt16LE(files.length, 10); end.writeUInt32LE(all.length, 12); end.writeUInt32LE(at, 16)
  return Buffer.concat([...parts, all, end])
}

/** A signed package of a module: `more` is added to its manifest. */
export function pack(maker, { id, name, version, summary, asks = [], status = 'stable', more = {} }) {
  const manifest = {
    id, name, version, summary, status, publisher: 'someone', license: 'MIT', api: '7', server: '>=0.10.0-alpha',
    ...(status === 'incomplete' ? { statusNote: 'It has no sound yet.' } : {}),
    permissions: asks.map(([capability, optional]) => ({ capability, why: `The test asks for ${capability}.`, optional: !!optional })), ...more,
  }
  const files = [['witty.json', Buffer.from(JSON.stringify(manifest))], ['LICENSE', Buffer.from(`The made-up licence of ${name}.`)]]
  const digests = Buffer.from(files.map(([n, b]) => `${digest(b)}  ${n}\n`).join(''))
  return zip([...files, ['META-INF/DIGESTS', digests], ['META-INF/SIGNATURE', Buffer.from(maker.line(digests))]])
}

/** Opens the store. `offer` replaces everything it has; a module's newest version comes first. */
export async function openStore() {
  const files = new Map(), owner = key(), maker = key()
  const server = createServer((req, res) => {
    const found = files.get(req.url)
    res.writeHead(found ? 200 : 404)
    res.end(found)
  })
  await new Promise((done) => server.listen(0, '127.0.0.1', done))
  server.unref()
  const base = `http://127.0.0.1:${server.address().port}`
  return {
    url: base + '/catalog.json', maker, stranger: key(),
    offer(modules) {
      files.clear()
      const listed = modules.map(({ id, name, summary, categories = ['tools'], versions }) => ({
        id, name, summary, categories, publisher: maker.shown, repo: 'someone/modules',
        versions: versions.map((v) => {
          const bytes = pack(maker, { id, name, summary, ...v }), path = `/${id}-${v.version}.wmod`
          files.set(path, bytes)
          return {
            version: v.version, api: '7', server: '>=0.10.0-alpha', status: v.status ?? 'stable', channel: 'stable', ...(v.status === 'incomplete' ? { statusNote: 'It has no sound yet.' } : {}),
            capabilities: (v.asks ?? []).map(([c]) => c), published: '2026-12-01T10:00:00Z', changelog: `## What's new\n- **Version ${v.version}** of ${name}`,
            packages: [{ platform: 'any-any', url: base + path, size: bytes.length, sha256: digest(bytes) }],
          }
        }),
      }))
      const catalog = Buffer.from(JSON.stringify({ format: 7, modules: listed }))
      files.set('/catalog.json', catalog)
      files.set('/catalog.json.sig', Buffer.from(owner.line(catalog)))
    },
    close: () => server.close(),
  }
}
