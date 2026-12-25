// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// One server, reached from this page: WittyRelay's browser half (docs/BROWSER.md there). The connection, the sign-in it
// carries, and joining again when it is gone.
import init, { Way, enrol, read_file, type Answer } from '@wittywilla/wittyrelay-browser'
import { keep, type Kept } from './keep'

export type Contents = { server: { id: string; name: string }; addrs: string[]; invite?: { secret: string } }
export type Read = { contents?: Contents; locked?: boolean; bad?: string }
/** `noway`: a relay for everybody introduced the two, and no straight way exists between them. */
export class Unreached extends Error { constructor(readonly why: 'noway' | 'unreachable' | 'refused', detail = '') { super(detail) } }

let ready: Promise<unknown> | undefined
const wasm = () => (ready ??= init())

export async function readFile(bytes: Uint8Array, password?: string): Promise<Read> {
  await wasm()
  return JSON.parse(read_file(bytes, password)) as Read
}

// A page out of sight this long may have lost its connection without hearing of it; and how long it then has to answer.
const AWAY_MS = 5000
const ANSWER_MS = 4000

export class Link {
  private way: Way
  private joining: Promise<void> | undefined
  /** Set once "Remember this device" holds: every new sign-in is kept too. */
  remember = false
  token = ''

  private constructor(readonly id: string, readonly name: string, private addrs: string[], private seed: Uint8Array) {
    this.way = new Way(seed)
    let since = 0
    document.addEventListener('visibilitychange', () => {
      if (document.hidden) since = Date.now()
      else if (since && Date.now() - since > AWAY_MS) this.back()
    })
  }

  /**
   * Seen again. Phones stop a page nobody looks at, and its connection ends on the other side while this one still
   * believes in it: whatever was asked would wait for nothing. So it is tried first, and made again when it is silent.
   */
  private back() {
    if (this.joining || !this.way.way(this.id)) return
    this.joining = (async () => {
      const there = await Promise.race([
        this.way.whereabouts(this.id).then(() => true, () => false),
        new Promise<boolean>((done) => setTimeout(done, ANSWER_MS, false)),
      ])
      if (there) return
      this.way.leave(this.id)
      await this.reach()
    })().finally(() => { this.joining = undefined })
    // Whoever asks next hears of it, or tries again.
    this.joining.catch(() => undefined)
  }

  /** A new device, from a file with an invitation: enrols, connects, and signs in with the code the server gives. */
  static async enrolled(c: Contents, device: string): Promise<Link> {
    await wasm()
    if (!c.invite) throw new Unreached('refused', 'no invitation')
    const seed = crypto.getRandomValues(new Uint8Array(32))
    const answer = JSON.parse(await enrol(c.server.id, c.addrs, c.invite.secret, device, seed)) as { ok: boolean; reason?: string; code?: string }
    if (!answer.ok || !answer.code) throw new Unreached('refused', answer.reason)
    const link = new Link(c.server.id, c.server.name, c.addrs, seed)
    await link.join()
    const said = await link.ask('POST', '/api/v2/pairings/redeem', ['content-type', 'application/json'], new TextEncoder().encode(JSON.stringify({ code: answer.code, device, platform: 'web' })))
    const body = await whole(said)
    if (said.status >= 300) throw new Unreached('refused', 'sign-in ' + said.status)
    link.token = (JSON.parse(body) as { token: string }).token
    return link
  }

  static async again(k: Kept): Promise<Link> {
    await wasm()
    const link = new Link(k.id, k.name, k.addrs, k.seed)
    link.token = k.token
    link.remember = true
    await link.join()
    return link
  }

  /** Connects, and looks for a straight way while a relay is in use. One attempt at a time. */
  join(): Promise<void> {
    return (this.joining ??= this.reach().finally(() => { this.joining = undefined }))
  }

  private async reach(): Promise<void> {
    let how: string
    try { how = await this.way.connect(this.id, this.addrs) } catch (e) { throw new Unreached('unreachable', String(e)) }
    if (how !== 'direct') {
      // The person's own relay goes on working without a straight way; a relay for everybody carries nothing.
      try { await this.way.meet(this.id, this.addrs) } catch (e) { if (how !== 'relayed') throw new Unreached('noway', String(e)) }
    }
    try { this.addrs = await this.way.whereabouts(this.id) } catch { /* the ones it has */ }
  }

  /** Asks the server, with this sign-in. Never a cookie. */
  async ask(method: string, path: string, headers: string[], body?: Uint8Array): Promise<Answer> {
    if (this.joining || !this.way.way(this.id)) await this.join()
    const all = this.token ? [...headers, 'authorization', 'Bearer ' + this.token] : headers
    return this.way.ask(this.id, method, path, all, body)
  }

  async signedIn(token: string): Promise<void> {
    this.token = token
    await this.save()
  }

  async save(): Promise<void> {
    if (this.remember) await keep({ id: this.id, name: this.name, addrs: this.addrs, seed: this.seed, token: this.token })
  }

  leave() { this.way.leave(this.id) }
}

/** A short answer's whole body, as text. */
export async function whole(a: Answer): Promise<string> {
  const pieces: Uint8Array[] = []
  for (let p; (p = await a.next());) pieces.push(p)
  return new TextDecoder().decode(await new Blob(pieces as BlobPart[]).arrayBuffer())
}
