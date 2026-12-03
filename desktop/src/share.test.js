// Screen sharing without a screen: the steps around the system picker, with a stand-in picker.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { startShare, stopShare, fitShare, shareWords } from './share.js'

const fakeTrack = () => ({ stopped: false, stop() { this.stopped = true }, getSettings: () => ({ width: 2560, height: 1440 }) })
const fakeStream = (t) => ({ getVideoTracks: () => [t], getTracks: () => [t] })

test('a cancelled system picker starts no capture and the other side hears "cancelled"', async () => {
  const sent = [], begun = []
  for (const name of ['NotAllowedError', 'AbortError']) {
    sent.length = 0
    const r = await startShare({ pick: async () => { throw Object.assign(new Error('cancelled'), { name }) }, begin: (t) => begun.push(t), send: (b) => sent.push(b.state) })
    assert.deepEqual(sent, ['asking', 'cancelled'])
    assert.equal(r.ok, false); assert.equal(r.cancelled, true)
  }
  assert.equal(begun.length, 0, 'nothing was encoded')
})

test('a stream without a picture is treated as cancelled and released', async () => {
  const sent = [], begun = []
  let stopped = false
  const r = await startShare({ pick: async () => ({ getVideoTracks: () => [], getTracks: () => [{ stop: () => { stopped = true } }] }), begin: (t) => begun.push(t), send: (b) => sent.push(b.state) })
  assert.equal(r.ok, false); assert.ok(stopped); assert.equal(begun.length, 0)
  assert.deepEqual(sent, ['asking', 'cancelled'])
})

test('a share starts after the picker, stops every track, and can start again', async () => {
  const sent = []
  for (let round = 0; round < 2; round++) {
    const t = fakeTrack(), begun = []
    const r = await startShare({ pick: async () => fakeStream(t), begin: (x) => begun.push(x), send: (b) => sent.push(b) })
    assert.ok(r.ok); assert.equal(begun[0], t)
    assert.deepEqual(sent.at(-1), { t: 'video.share', state: 'on', w: 2560, h: 1440 })
    let ended = false
    stopShare({ stream: r.stream, end: () => { ended = true }, send: (b) => sent.push(b) })
    assert.ok(t.stopped && ended)
    assert.equal(sent.at(-1).state, 'off')
  }
  assert.deepEqual(sent.map((b) => b.state), ['asking', 'on', 'off', 'asking', 'on', 'off'])
})

test('shared pictures are scaled down to the cap, keep their shape, and have even sizes', () => {
  assert.deepEqual(fitShare(2560, 1440, 1080), [1920, 1080])
  assert.deepEqual(fitShare(1280, 720, 1080), [1280, 720], 'never scaled up')
  assert.deepEqual(fitShare(1080, 2400, 1080), [486, 1080], 'a phone held upright')
  assert.deepEqual(fitShare(3440, 1440, 1080), [1920, 804], 'ultra-wide stays within 1920 wide')
  assert.deepEqual(fitShare(1366, 768, 720), [1280, 720])
  assert.deepEqual(fitShare(0, 0, 1080), [0, 0])
})

test('the viewer says what happened in words', () => {
  assert.equal(shareWords('off', 'Sam'), 'Sam stopped sharing')
  assert.equal(shareWords('cancelled', 'Sam'), 'Sam cancelled sharing')
  assert.equal(shareWords('asking', 'Sam'), 'Sam is choosing what to share…')
  assert.equal(shareWords('on', 'Sam'), '')
})
