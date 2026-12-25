// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { currentStep, doneBefore, plan } from './steps.ts'

const quick = { advanced: false, askData: false, moduleSteps: [] }
const ids = (f) => plan(f).map((s) => s.id)

test('quick setup asks little, and a module’s step comes with the media', () => {
  assert.deepEqual(ids(quick), ['welcome', 'account', 'people', 'modules', 'media', 'bring', 'look', 'ready'])
  assert.deepEqual(ids({ ...quick, moduleSteps: [{ module: 'm', step: 's', label: 'S' }] }).slice(4, 6), ['media', 'module:m:s'])
})

test('advanced setup and a server without a data folder chosen add steps', () => {
  assert.ok(ids({ ...quick, askData: true }).includes('storage'))
  for (const id of ['locale', 'name', 'details', 'logos', 'music', 'listings', 'network', 'remote', 'twostep']) assert.ok(ids({ ...quick, advanced: true }).includes(id))
})

test('the account steps are only for a server without one', () => {
  const steps = plan(quick)
  assert.equal(currentStep(steps, 'media', false).id, 'welcome')
  assert.equal(currentStep(steps, 'account', true).id, 'people')
  assert.equal(currentStep(steps, 'module:gone:x', true).id, 'media')
  assert.deepEqual(doneBefore('media'), ['welcome', 'account', 'modules'])
})
