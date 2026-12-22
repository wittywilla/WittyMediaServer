// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { changed, enabled, controlOf, formValues, problemOf, problems, shown, withChanges } from './controlsModel.ts'

const row = (control, id = control.name + (control.option || '')) => ({ type: 'ListItem', id, props: { control } })
const rows = [
  row({ type: 'switch', name: 'remote', value: false }),
  row({ type: 'field', name: 'port', input: 'number', value: 8096, min: 1, max: 65535, required: true, showIf: { name: 'remote' } }),
  row({ type: 'check', name: 'parts', option: 'media', value: true }),
  row({ type: 'check', name: 'parts', option: 'users', value: false }),
  row({ type: 'field', name: 'key', value: '', enabledIf: { name: 'parts', equals: 'users' } }),
  row({ type: 'field', name: 'note', value: 'x', showIf: { name: 'parts', equals: 'media', not: true } }),
  row({ type: 'radio', name: 'how', option: 'fast', value: true }),
  row({ type: 'radio', name: 'how', option: 'slow', value: false }),
  row({ type: 'secret', name: 'password', hasValue: true }),
]
const form = [{ type: 'List', id: 'l', children: rows }]

test('conditions follow the values of the rows around them, as they are changed', () => {
  assert.equal(shown(rows[1], rows), false)
  assert.equal(enabled(controlOf(rows[4]), rows), false)
  assert.equal(shown(rows[5], rows), false)
  const now = withChanges(rows, { remote: true, 'parts\u0000users': true, 'parts\u0000media': false })
  assert.equal(shown(now[1], now), true)
  assert.equal(enabled(controlOf(now[4]), now), true)
  assert.equal(shown(now[5], now), true)
  assert.equal(shown({ type: 'ListItem', id: 'plain' }, rows), true)
})

test('a Form sends what shows: ticks as a list, a radio as its choice, a secret only when typed, an emptied field as empty', () => {
  assert.deepEqual(formValues(form), { remote: false, parts: ['media'], key: '', how: 'fast' })
  assert.deepEqual(formValues(form, { remote: true, port: '9000', 'parts\u0000users': true, how: 'slow', password: 'new one', key: 'k' }),
    { remote: true, port: 9000, parts: ['media', 'users'], key: 'k', how: 'slow', password: 'new one' })
  assert.equal(formValues(form, { remote: true, port: '' }).port, null)
})

test('there is something to save only while a value isn’t what the server has', () => {
  assert.equal(changed(form, {}), false)
  assert.equal(changed(form, { remote: true }), true)
  assert.equal(changed(form, { remote: false, how: 'fast' }), false, 'changed and changed back')
  assert.equal(changed(form, { password: 'x' }), true)
})

test('what is wrong is said in words, and only of what shows and can be changed', () => {
  const none = () => ''
  assert.equal(problemOf({ type: 'field', required: true }, '', none), 'This can’t be empty.')
  assert.equal(problemOf({ type: 'secret', required: true, hasValue: true }, '', none), '')
  assert.equal(problemOf({ type: 'field', input: 'number', min: 1, max: 9 }, '12', none), 'This can’t be more than 9.')
  assert.equal(problemOf({ type: 'field', input: 'number' }, '1x', none), 'This has to be a number.')
  assert.equal(problemOf({ type: 'field', minLength: 3 }, 'éé', none), 'This needs at least 3 characters.')
  assert.equal(problemOf({ type: 'field', pattern: '[a-z]+', patternHint: 'Small letters only' }, 'aB', none), 'Small letters only')
  assert.equal(problemOf({ type: 'field', pattern: 'a|b' }, 'ax', none), 'This isn’t written the right way.', 'the whole text, also with |')
  assert.equal(problemOf({ type: 'field', pattern: '(' }, 'x', none), '', 'a pattern this browser can’t read is the server’s to check')
  assert.equal(problemOf({ type: 'secret', matches: 'password' }, 'a', () => 'b'), 'These don’t match.')
  assert.equal(problemOf({ type: 'secret', matches: 'password' }, '', () => 'b'), 'These don’t match.', 'left empty while the other is typed')
  assert.deepEqual(problems(form, { port: '' }), {}, 'the port doesn’t show')
  assert.deepEqual(problems(form, { remote: true, port: '' }), { port: 'This can’t be empty.' })
})
