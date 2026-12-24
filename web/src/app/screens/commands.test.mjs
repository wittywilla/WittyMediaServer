// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { asksFirst, commandRequest, readReply, refreshSections, sectionOf, setControls, stepsOf, playsQueue } from './commands.ts'

test('a command posts its screen, section, item and params, and nothing empty', () => {
  assert.deepEqual(commandRequest('home', { type: 'command', op: 'watched.set', item: '42' }), { screen: 'home', item: '42' })
  assert.deepEqual(commandRequest('settings-backup', { type: 'command', op: 'backup.run', params: { keep: 3 } }, 'now', { confirm: { password: 'x' } }),
    { screen: 'settings-backup', section: 'now', params: { keep: 3, confirm: { password: 'x' } } })
})

test('a 200 is an Answer, a 501 is a server that needs updating', () => {
  assert.deepEqual(readReply(200, { refresh: true }), { kind: 'answer', answer: { refresh: true } })
  assert.deepEqual(readReply(501, null), { kind: 'newer' })
})

test('a Problem is a failure with its title, detail and fix; one with no title gets words of its own', () => {
  assert.deepEqual(readReply(403, { title: 'Only administrators', detail: 'Ask one.', fix: 'Sign in as one.', code: 'forbidden' }),
    { kind: 'failed', failure: { status: 403, title: 'Only administrators', detail: 'Ask one.', fix: 'Sign in as one.', code: 'forbidden' } })
  assert.equal(readReply(413, null).failure.title, 'That file is too large.')
  assert.equal(readReply(0, undefined).failure.title, 'The server couldn’t be reached.')
})

test('a 422 naming controls is shown as their errors', () => {
  assert.deepEqual(readReply(422, { title: 'Check', errors: { port: 'Use 1024 to 65535.' } }), { kind: 'answer', answer: { errors: { port: 'Use 1024 to 65535.' } } })
  assert.equal(readReply(422, { title: 'Bad', errors: ['x'] }).kind, 'failed')
})

test('an Answer is carried out in its order: set, replace, refresh, go, close, message', () => {
  const go = { type: 'navigate', to: '/next', as: 'layer' }
  assert.deepEqual(stepsOf({ message: 'Saved', tone: 'success', close: true, go, refresh: ['a', 'b'], replace: [{ id: 'n', type: 'Text' }], set: { folder: '/m' } }).map((s) => s.do),
    ['set', 'replace', 'refresh', 'go', 'close', 'message'])
  assert.deepEqual(stepsOf({ refresh: true }), [{ do: 'refresh', sections: 'page' }])
  assert.deepEqual(stepsOf({ message: 'Hi', tone: 'odd' }), [{ do: 'message', text: 'Hi', tone: 'info' }])
  assert.deepEqual(stepsOf({}), [])
})

test('errors stop everything else', () => {
  assert.deepEqual(stepsOf({ errors: { name: 'Needed.' }, refresh: true, message: 'Saved' }), [{ do: 'errors', errors: { name: 'Needed.' } }])
  assert.deepEqual(stepsOf({ errors: {}, refresh: true }), [{ do: 'refresh', sections: 'page' }])
})

test('a command is sent from the section it was pressed in', () => {
  const root = { id: 'p', type: 'Page', children: [{ id: 's1', type: 'List', children: [{ id: 'r1', type: 'ListItem' }] }, { id: 's2', type: 'Form', children: [{ id: 'l', type: 'List', children: [{ id: 'r2', type: 'ListItem' }] }] }] }
  assert.equal(sectionOf(root, 'r2'), 's2')
  assert.equal(sectionOf(root, 'r1'), 's1')
  assert.equal(sectionOf(root, 'nowhere'), undefined)
})

test('an Answer sets controls by name and leaves the rest as they were', () => {
  const other = { id: 'b', type: 'ListItem', props: { control: { type: 'switch', name: 'other', value: true } } }
  const root = { id: 'p', type: 'Page', children: [{ id: 'a', type: 'ListItem', props: { title: 'Folder', control: { type: 'path', name: 'folder', value: '/old' } } }, other] }
  const next = setControls(root, { folder: '/new' })
  assert.equal(next.children[0].props.control.value, '/new')
  assert.equal(next.children[0].props.title, 'Folder')
  assert.equal(next.children[1], other, 'an untouched row is the same object')
  assert.equal(root.children[0].props.control.value, '/old', 'the page it came from is not changed')
})

test('a command asks first when it has a question, a password or a phrase', () => {
  assert.equal(asksFirst({ type: 'command', op: 'x' }), false)
  assert.equal(asksFirst({ type: 'command', op: 'x', confirm: 'Sure?' }), true)
  assert.equal(asksFirst({ type: 'command', op: 'x', reauth: 'password' }), true)
  assert.equal(asksFirst({ type: 'command', op: 'x', phrase: 'Den' }), true)
})

test('a refresh of named sections takes only them from the fresh page; the rest stays as drawn', () => {
  const drawn = { id: 'p', children: [
    { id: 'a', kind: 'rows', children: [{ id: 'a1' }, { id: 'a2' }, { id: 'a3-filled-here' }] },
    { id: 'b', kind: 'form', children: [{ id: 'b1', value: 'typed' }] },
    { id: 'c', kind: 'rows', children: [{ id: 'c1' }] },
  ] }
  const fresh = { id: 'p', children: [
    { id: 'a', kind: 'rows', children: [{ id: 'a1' }] },
    { id: 'b', kind: 'form', children: [{ id: 'b1', value: 'server' }] },
    { id: 'new', kind: 'rows' },
  ] }
  const out = refreshSections(drawn, fresh, ['b', 'c', 'missing', 'new'])
  assert.deepEqual(out.children.map((n) => n.id), ['a', 'b'], 'c is gone from the fresh page; new is not drawn yet; missing is ignored')
  assert.equal(out.children[0], drawn.children[0], 'a is not named, so it keeps the rows filled in here')
  assert.equal(out.children[1], fresh.children[1], 'b comes from the fresh page')
  assert.equal(refreshSections(drawn, fresh, []), drawn, 'nothing named changes nothing')
  const deep = { id: 'p', children: [{ id: 'tab', children: [{ id: 'x', v: 1 }] }] }
  assert.equal(refreshSections(deep, { id: 'p', children: [{ id: 'tab', children: [{ id: 'x', v: 2 }] }] }, ['x']).children[0].children[0].v, 2, 'a section inside a tab is found too')
})

test('queue.play answered with a play opens the queue; other plays stay plays', () => {
  const play = { type: 'play', item: '7' }
  assert.equal(playsQueue({ type: 'command', op: 'queue.play', item: '3' }, play), true)
  assert.equal(playsQueue({ type: 'command', op: 'queue.add', item: '3' }, play), false)
  assert.equal(playsQueue({ type: 'command', op: 'queue.play', item: '3' }, { type: 'navigate', to: '/' }), false)
})
