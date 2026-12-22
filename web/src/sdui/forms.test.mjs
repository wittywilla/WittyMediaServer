// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import test from 'node:test'
import assert from 'node:assert/strict'
import { controlOf, formValues } from './controlsModel.ts'
import { saveAction, withValue } from './formsModel.ts'

test('a row\'s control is the one its ListItem props carry, and a row without one is plain', () => {
  assert.equal(controlOf({ type: 'ListItem', id: 'a', props: { control: { type: 'switch', value: true } } }).type, 'switch')
  assert.equal(controlOf({ type: 'ListItem', id: 'b', props: { title: 'Plain' } }), undefined)
  assert.equal(controlOf({ type: 'ListItem', id: 'c' }), undefined)
})

test('a switch runs its row as the server worked it out; the others add the new value', () => {
  const a = { type: 'command', op: 'x.y', params: { value: false } }
  assert.deepEqual(withValue(a, { type: 'switch' }, true), a)
  assert.deepEqual(withValue({ type: 'command', op: 'x.y' }, { type: 'slider' }, 3), { type: 'command', op: 'x.y', params: { value: 3 } })
})

test('Save runs the Form\'s command with every named value', () => {
  assert.deepEqual(saveAction({ type: 'command', op: 'wittyplay.online.set' }, { sharePlaying: false }), { type: 'command', op: 'wittyplay.online.set', params: { sharePlaying: false } })
  assert.equal(saveAction(undefined, {}), undefined)
})

test('Save sends every named control, a number field as a number and an empty one as empty, so it can be cleared', async () => {
  const nodes = [{ type: 'List', id: 'l', children: [
    { type: 'ListItem', id: 'a', props: { control: { type: 'field', name: 'rule.yearFrom', input: 'number', value: '1990' } } },
    { type: 'ListItem', id: 'b', props: { control: { type: 'field', name: 'rule.title', value: '' } } },
    { type: 'ListItem', id: 'c', props: { control: { type: 'switch', name: 'shared', value: true } } },
  ] }]
  assert.deepEqual(formValues(nodes, {}), { 'rule.yearFrom': 1990, 'rule.title': '', shared: true })
  assert.deepEqual(formValues(nodes, { 'rule.yearFrom': '2001', 'rule.title': 'Old', shared: false }), { 'rule.yearFrom': 2001, 'rule.title': 'Old', shared: false })
})

test('a stored secret sends nothing unless a new one is typed', () => {
  const rows = [
    { type: 'ListItem', id: 'p', props: { control: { type: 'secret', name: 'password', hasValue: true, value: 'never-sent' } } },
    { type: 'ListItem', id: 'n', props: { control: { type: 'field', name: 'name', value: 'Den' } } },
  ]
  assert.deepEqual(formValues(rows, {}), { name: 'Den' })
  assert.deepEqual(formValues(rows, { password: 'typed' }), { name: 'Den', password: 'typed' })
})

test('a tick box and a radio run their row as the server worked it out, as a switch does', () => {
  const a = { type: 'command', op: 'x', params: { on: true } }
  assert.deepEqual(withValue(a, { type: 'check' }, true), a)
  assert.deepEqual(withValue(a, { type: 'radio' }, true), a)
})
