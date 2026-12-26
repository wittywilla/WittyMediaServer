// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The player's decisions that need no screen.
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { buttonsOn, commandFor, discKeyFor, drawnShare, eyeRects, filmTitle, framePoint, inJavaMenu, menuHasKeys, javaKeyFor, labelName, neighbour, pictureRect, savesProgress, seriesTitles, skipKey, stepChapter, subWindow } from './plan.ts'

test('keys: play, menu, scenes, tracks, media keys and back', () => {
  for (const k of [' ', 'k', 'MediaPlayPause']) assert.equal(commandFor(k), 'toggle')
  for (const k of ['m', 'ContextMenu']) assert.equal(commandFor(k), 'menu')
  assert.equal(commandFor('t'), 'title')
  assert.deepEqual([commandFor('MediaPlay'), commandFor('MediaPause'), commandFor('j'), commandFor('l')], ['play', 'pause', 'rew', 'ff'])
  assert.equal(commandFor('Backspace'), 'back')
  assert.equal(commandFor('r'), 'remote')
  assert.equal(commandFor('f'), 'fullscreen')
  assert.equal(commandFor('a'), 'audio')
  assert.equal(commandFor('s'), 'subtitle')
  for (const k of ['n', 'PageDown', 'MediaTrackNext']) assert.equal(commandFor(k), 'next')
  for (const k of ['p', 'PageUp', 'MediaTrackPrevious']) assert.equal(commandFor(k), 'prev')
  assert.equal(commandFor('MediaStop'), 'stop')
  assert.equal(commandFor('MediaRewind'), 'rew')
  assert.equal(commandFor('MediaFastForward'), 'ff')
  for (const k of ['Escape', 'GoBack', 'BrowserBack', 'Back', 'XF86Back']) assert.equal(commandFor(k), 'back')
  assert.equal(commandFor('7'), 'digit7')
  assert.equal(commandFor('q'), null)
})

test('a Blu-ray Java application gets the arrows, Enter, Menu, digits and F1 to F4 as colours', () => {
  assert.equal(javaKeyFor('ArrowLeft'), 'left')
  assert.equal(javaKeyFor('Enter'), 'enter')
  assert.equal(javaKeyFor('m'), 'menu')
  assert.equal(javaKeyFor('F1'), 'red')
  assert.equal(javaKeyFor('F4'), 'blue')
  assert.equal(javaKeyFor('3'), 'digit3')
  assert.equal(javaKeyFor('x'), null)
})

test('next scene: the following one, and on to the disc from the last (or only) one', () => {
  const ch = [0, 100, 200]
  assert.deepEqual(stepChapter(ch, 50, 1), { do: 'seek', to: 100 })
  assert.deepEqual(stepChapter(ch, 150, 1), { do: 'seek', to: 200 })
  assert.deepEqual(stepChapter(ch, 250, 1), { do: 'ended' })
  assert.deepEqual(stepChapter([0], 10, 1), { do: 'ended' })
})

test('previous scene: starts this one over after three seconds, else the one before; the first picture goes to the disc', () => {
  const ch = [0, 100, 200]
  assert.deepEqual(stepChapter(ch, 150, -1), { do: 'seek', to: 100 })
  assert.deepEqual(stepChapter(ch, 101, -1), { do: 'seek', to: 0 })
  assert.deepEqual(stepChapter([0], 2, -1), { do: 'key', key: 'prev' })
  assert.deepEqual(stepChapter([0], 20, -1), { do: 'seek', to: 0 })
  assert.equal(stepChapter([], 20, 1)?.do, 'ended')
  assert.equal(stepChapter([], 20, -1), null)
})

test('a tap lands on the disc frame, or nowhere when outside the picture', () => {
  const rect = { left: 100, top: 50, width: 960, height: 540 }
  assert.deepEqual(framePoint(100 + 480, 50 + 270, { left: 0, top: 0 }, rect), { x: 960, y: 540 })
  assert.deepEqual(framePoint(110 + 480, 60 + 270, { left: 10, top: 10 }, rect), { x: 960, y: 540 })
  assert.equal(framePoint(50, 100, { left: 0, top: 0 }, rect), null)
  assert.equal(framePoint(100 + 960, 100, { left: 0, top: 0 }, rect), null)
  assert.equal(framePoint(5, 5, { left: 0, top: 0 }, { left: 0, top: 0, width: 0, height: 0 }), null)
})

test('the picture is as large as fits, in the disc\'s own shape', () => {
  assert.deepEqual(pictureRect(1600, 900, '16:9', false), { left: 0, top: 0, width: 1600, height: 900 })
  assert.deepEqual(pictureRect(1600, 900, '4:3', false), { left: 200, top: 0, width: 1200, height: 900 })
  assert.deepEqual(pictureRect(1000, 1000, undefined, false), { left: 0, top: 219, width: 1000, height: 563 })
  const fill = pictureRect(1600, 1000, '16:9', true)
  assert.ok(fill.width >= 1600 && fill.height >= 1000)
})

test('buttons work from their start until their end, and a menu with neither always has them', () => {
  assert.equal(buttonsOn({}, 0), true)
  assert.equal(buttonsOn({ buttonsFromSec: 2 }, 1), false)
  assert.equal(buttonsOn({ buttonsFromSec: 2 }, 2), true)
  assert.equal(buttonsOn({ buttonsUntilSec: 5 }, 5), false)
})

test('moving along the disc\'s links', () => {
  const b = (n, o) => ({ n, x1: 0, y1: 0, x2: 1, y2: 1, up: 0, down: 0, left: 0, right: 0, ...o })
  const list = [b(1, { down: 2 }), b(2, { up: 1, down: 2 }), b(3)]
  assert.equal(neighbour(list, list[0], 'down')?.n, 2)
  assert.equal(neighbour(list, list[1], 'down'), null) // itself
  assert.equal(neighbour(list, list[0], 'left'), null) // nowhere
  assert.equal(neighbour(list, undefined, 'up'), null)
})

test('subtitle windows are two minutes, with the next fetched late in one', () => {
  assert.deepEqual(subWindow(10), { w: 0, prefetch: false })
  assert.deepEqual(subWindow(100), { w: 0, prefetch: true })
  assert.deepEqual(subWindow(125), { w: 1, prefetch: false })
})

test('Play movie plays the main title, which may be playlist 0', () => {
  assert.equal(filmTitle(0), 0)
  assert.equal(filmTitle(7), 7)
  assert.equal(filmTitle(undefined), 1)
  assert.equal(filmTitle(-1), 1)
})

test('3D: each eye is its half of the picture, the left eye first', () => {
  assert.deepEqual(eyeRects('sbs', 1920, 1080), [{ left: 0, top: 0, width: 960, height: 1080 }, { left: 960, top: 0, width: 960, height: 1080 }])
  assert.deepEqual(eyeRects('ou', 1920, 1080), [{ left: 0, top: 0, width: 1920, height: 540 }, { left: 0, top: 540, width: 1920, height: 540 }])
})

test('only the film’s place is saved, and not one episode’s of several titles', () => {
  assert.equal(savesProgress(1, 1, []), true)
  assert.equal(savesProgress(0, 0, []), true, 'a Blu-ray’s film may be playlist 0')
  assert.equal(savesProgress(1, 4, []), false, 'a trailer or an extra')
  assert.equal(savesProgress(undefined, 1, []), false)
  assert.equal(savesProgress(3, 3, [3, 4, 5]), false, 'one episode of a series disc')
  assert.equal(savesProgress(8, 8, [3, 4, 5]), true, 'the title that plays them all')
  assert.equal(savesProgress(1, 1, [1, 1, 1]), true, 'episodes that are parts of one title')
})

test('a series disc keeps a place for each episode that is a title of its own', () => {
  assert.deepEqual(seriesTitles([3, 4, 3, 5]), [3, 4, 5])
  assert.deepEqual(seriesTitles([1, 1, 1]), [], 'parts of one title keep the film’s place')
  assert.deepEqual(seriesTitles([]), [])
})

test('a Java menu is up before the film, in a locked loop, and when it draws over the film', () => {
  const title = (ttn, locks) => ({ kind: 'title', bdj: {}, title: { ttn, locks } })
  assert.equal(inJavaMenu({ kind: 'menu', bdj: {} }, 1, false), true)
  assert.equal(inJavaMenu({ kind: 'menu' }, 1, true), false, 'a menu without Java is the player\'s to draw')
  assert.equal(inJavaMenu(title(20, ['seek', 'pause']), 1, false), true, 'the menu\'s loop')
  assert.equal(inJavaMenu(title(20, ['seek']), 1, false), false, 'an extra that may be paused')
  assert.equal(inJavaMenu(title(1, ['seek', 'pause']), 1, false), false, 'the film')
  assert.equal(inJavaMenu(title(1), 1, true), true, 'a pop-up over the film')
  assert.equal(inJavaMenu({ kind: 'stop', bdj: {} }, 1, true), false)
  assert.equal(inJavaMenu(null, 1, true), false)
})

test('Skip sends the key the disc allows, on its clips only', () => {
  const clip = (skip, more) => ({ kind: 'menu', media: { type: 'clip', ...more }, bdj: { skip } })
  assert.equal(skipKey(clip('next'), false), 'next')
  assert.equal(skipKey(clip('menu'), false), 'menu')
  assert.equal(skipKey(clip(undefined), false), null, 'the disc forbids both, or the module doesn\'t say')
  assert.equal(skipKey(clip('next'), true), null, 'the menu is drawn')
  assert.equal(skipKey(clip('next', { loop: true }), false), null)
  assert.equal(skipKey({ ...clip('next'), media: { type: 'none' } }, false), null)
  assert.equal(skipKey({ ...clip('next'), kind: 'title' }, false), null)
  assert.equal(skipKey(null, false), null)
})

test('the keys that are the disc\'s in its Java menu: arrows, Enter, colours, digits and Back', () => {
  assert.deepEqual(['ArrowUp', 'Enter', 'F1', '7', 'Escape', 'Backspace', 'GoBack'].map(discKeyFor), ['up', 'enter', 'red', 'digit7', 'back', 'back', 'back'])
  for (const k of ['Tab', 'f', ' ']) assert.equal(discKeyFor(k), null)
})

test('a disc\'s menu has the keys from its first moment, before its buttons light up', () => {
  assert.equal(menuHasKeys({ kind: 'menu' }, false, false), true)
  assert.equal(menuHasKeys({ kind: 'title' }, false, true), true, 'a pop-up over the film')
  assert.equal(menuHasKeys({ kind: 'title' }, false, false), false)
  assert.equal(menuHasKeys({ kind: 'menu', bdj: {} }, false, false), false, 'a Java disc says when its menu is up')
  assert.equal(menuHasKeys({ kind: 'title', bdj: {} }, true, false), true)
  assert.equal(menuHasKeys(null, false, false), false)
})

test('how much of a menu\'s picture is drawn', () => {
  assert.equal(drawnShare([0, 0, 0, 0, 9, 9, 9, 255, 0, 0, 0, 8, 1, 1, 1, 9]), 0.5)
  assert.equal(drawnShare([]), 0)
})

test('a disc\'s label reads as a name', () => {
  assert.equal(labelName('OUR_HOME__FILM'), 'Our Home Film')
  assert.equal(labelName('Our Home_Film'), 'Our Home Film')
  assert.equal(labelName(undefined), '')
})
