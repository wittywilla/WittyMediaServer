// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { back, changed, frameOf, handRows, keep, newSkip, noHistory, placed, problems, read, stepFor, timeOf, twice, view, write } from './timelineModel.ts'

const file = {
  format: 'wittyinfo', version: 2, language: 'en',
  cuts: [{ id: 'base', duration: 100 }],
  details: { title: 'Lantern Hill' },
  segments: [
    { id: 's1', type: 'intro', start: '0:10', end: 20, note: 'mine', origin: { how: 'checked' } },
    { id: 'x', type: 'studio', start: 0, end: 5 },
    { id: 'y', type: 'intro', start: 1, end: 2, cut: 'other' },
  ],
  absent: ['recap', 'black'],
  chapters: [{ id: 'c1', title: 'The gate', start: 0, thumbnailAt: 3 }, { id: 'h', title: 'Gap', start: 50, hidden: true }],
  filters: [{ id: 'f1', category: 'violence', level: 2, start: 30, end: 40, areas: [] }],
}

test('a time is seconds or a clock text', () => {
  assert.equal(timeOf(12.5), 12.5)
  assert.equal(timeOf('1:05'), 65)
  assert.equal(timeOf('soon'), null)
  assert.equal(timeOf(-1), null)
})

test('only what the player acts on, on the base cut, becomes rows', () => {
  const work = read(file)
  assert.deepEqual(work.skips.map((r) => [r.kind, r.start, r.end, r.action]), [['intro', 10, 20, 'button']])
  assert.deepEqual(work.scenes.map((r) => r.title), ['The gate'])
  assert.equal(work.marks.length, 1)
  assert.deepEqual(work.absent, ['recap'])
  assert.deepEqual(read(undefined), { skips: [], scenes: [], marks: [], absent: [] })
})

test('writing back keeps everything else, and an unmoved time as it was written', () => {
  const work = read(file)
  const out = write(file, work, { skips: true, scenes: true, marks: true }, 2)
  assert.deepEqual(out.details, file.details)
  assert.deepEqual(out.segments.map((s) => s.id).sort(), ['s1', 'x', 'y'])
  assert.deepEqual(out.segments.find((s) => s.id === 's1'), file.segments[0])
  assert.deepEqual([...out.absent].sort(), ['black', 'recap'])
  assert.equal(out.chapters.length, 2)
  assert.deepEqual(out.filters, file.filters)
})

test('a moved part loses what no longer holds; a new one gets a free id', () => {
  const work = read(file)
  work.skips[0] = { ...work.skips[0], start: 12 }
  work.skips.push({ ...newSkip('credits', 80, 100), action: 'auto' })
  work.scenes[0] = { ...work.scenes[0], start: 4 }
  const out = write(file, work, { skips: true, scenes: true }, 2)
  const intro = out.segments.find((s) => s.id === 's1')
  assert.equal(intro.start, 12)
  assert.equal(intro.origin, undefined)
  assert.equal(intro.note, 'mine')
  const credits = out.segments.find((s) => s.type === 'credits')
  assert.deepEqual(credits, { id: 's2', type: 'credits', start: 80, action: 'auto' })
  assert.equal(out.chapters.find((c) => c.id === 'c1').thumbnailAt, undefined)
})

test('a section not named is left alone, and an emptied one goes', () => {
  const none = { skips: [], scenes: [], marks: [], absent: [] }
  const out = write(file, none, { marks: true }, 2)
  assert.equal(out.filters, undefined)
  assert.deepEqual(out.segments, file.segments)
  assert.deepEqual(write(undefined, none, { skips: true }, 2), { format: 'wittyinfo', version: 2 })
})

test('changed says which sections differ', () => {
  const saved = read(file)
  assert.deepEqual(changed(saved, saved), { skips: false, scenes: false, marks: false })
  assert.equal(changed(saved, { ...saved, absent: [] }).skips, true)
  assert.equal(changed(saved, { ...saved, scenes: [] }).scenes, true)
})

test('marks set by hand become rows unless the file has that kind', () => {
  const segments = [
    { kind: 'intro', startMs: 1000, endMs: 2000, source: 'manual' },
    { kind: 'credits', startMs: 90000, endMs: 100000, source: 'manual' },
    { kind: 'recap', startMs: 0, endMs: 5000, source: 'detected' },
  ]
  assert.deepEqual(handRows(read(file), segments).map((r) => r.kind), ['credits'])
})

test('moving keeps the length and stays inside the video', () => {
  const row = read(file).skips[0]
  assert.deepEqual([placed(row, 'move', 95, 100).start, placed(row, 'move', 95, 100).end], [90, 100])
  assert.equal(placed(row, 'move', -5, 100).start, 0)
  assert.equal(placed(row, 'start', 50, 100).start, 19.9)
  assert.equal(placed(row, 'end', 5, 100).end, 10.1)
  assert.equal(placed(row, 'end', 200, 100).end, null)
  assert.equal(placed({ ...row, end: null }, 'move', 30, 100).end, null)
  assert.equal(placed(read(file).marks[0], 'end', 200, 100).end, 100)
})

test('what stops a save, and what only warns', () => {
  const work = read(file)
  assert.deepEqual(problems(work, 100), [])
  work.skips[0].end = 5
  work.scenes[0].title = ' '
  assert.deepEqual(problems(work, 100).map((p) => p.what), ['order', 'name'])
  assert.deepEqual(twice([newSkip('intro', 0, 100), newSkip('intro', 70, 100), newSkip('custom', 0, 100), newSkip('custom', 9, 100)]), ['intro'])
})

test('keys step by a second, ten with Shift, or a frame where known', () => {
  assert.equal(stepFor('ArrowRight', false, 0), 1)
  assert.equal(stepFor('ArrowLeft', true, 0), -10)
  assert.equal(stepFor('.', false, 0), null)
  assert.equal(stepFor('.', false, 0.04), 0.04)
  assert.equal(stepFor('Tab', false, 0), null)
})

test('the bar shows all of the video or a stretch inside it', () => {
  assert.deepEqual(view(100, 0, 50), [0, 100])
  assert.deepEqual(view(1000, 120, 0), [0, 120])
  assert.deepEqual(view(1000, 120, 990), [880, 1000])
})

test('a frame’s length needs several frames', () => {
  assert.equal(frameOf([0, 0.04]), 0)
  assert.ok(Math.abs(frameOf([0, 0.04, 0.08, 0.12, 0.16, 0.2]) - 0.04) < 1e-9)
})

test('undo: changes of one tag close together are one step', () => {
  let h = keep(noHistory(), 'a', 'drag1', 0)
  h = keep(h, 'b', 'drag1', 100)
  h = keep(h, 'c', '', 200)
  assert.deepEqual(h.past, ['a', 'c'])
  const step = back(h)
  assert.equal(step.to, 'c')
  assert.deepEqual(step.history.past, ['a'])
  assert.equal(back(noHistory()).to, undefined)
})
