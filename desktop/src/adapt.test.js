import { test } from 'node:test'
import assert from 'node:assert/strict'
import { budget, fallback, AUDIO_BPS } from './adapt.js'

test('sound comes off the top, then the camera gets most of the rest up to its cap', () => {
  const b = budget(1_000_000, { camLines: 720, maxFps: 30 })
  assert.equal(b.cam, Math.round((1_000_000 - AUDIO_BPS) * 0.85))
  assert.equal(b.camFps, 30)
  assert.equal(budget(10_000_000, { camLines: 720, maxFps: 30 }).cam, 1_500_000)
  // Very slow: the camera keeps a floor and drops to 15 pictures a second.
  const slow = budget(200_000, { camLines: 720, maxFps: 30 })
  assert.equal(slow.cam, 115_600)
  assert.equal(slow.camFps, 15)
})

test('data saver caps the camera and the share', () => {
  const b = budget(10_000_000, { camLines: 1080, maxFps: 30, dataSaver: true })
  assert.deepEqual([b.cam, b.camFps], [300_000, 15])
  const s = budget(10_000_000, { camLines: 1080, maxFps: 30, dataSaver: true, share: { lines: 1080, fps: 15 } })
  assert.equal(s.share, 500_000)
  assert.equal(s.shareFps, 5)
})

test('a share on a tight link gives up pictures per second, not sharpness', () => {
  const o = { camLines: 720, share: { lines: 1080, fps: 15 } }
  const full = budget(5_000_000, o), at2m = budget(2_000_000, o), at1m = budget(1_000_000, o), at500k = budget(500_000, o)
  assert.equal(full.shareFps, 15)
  assert.equal(at2m.shareFps, 15)
  assert.ok(at1m.shareFps < 15 && at500k.shareFps < at1m.shareFps, `${at1m.shareFps} then ${at500k.shareFps}`)
  assert.ok(at500k.shareFps >= 2)
  // The bits per picture stay near what full speed needs: the rate falls with the frame rate.
  const perPic = (b) => b.share / b.shareFps
  assert.ok(perPic(at500k) > (2_500_000 * 0.4 / 15) * 0.8, `${perPic(at500k)} per picture`)
})

test('pictures stop after 4 s too slow, come back when there is room, and are retried', () => {
  const f = fallback()
  assert.equal(f.step(150_000, 0), 'send')
  assert.equal(f.step(150_000, 3_000), 'send')
  assert.equal(f.step(150_000, 4_000), 'pause')
  assert.equal(f.step(500_000, 5_000), 'pause')
  assert.equal(f.step(500_000, 9_000), 'send')
  // Paused again; no room comes back, but it is tried again after 20 s.
  f.step(100_000, 10_000); assert.equal(f.step(100_000, 14_000), 'pause')
  assert.equal(f.step(100_000, 33_000), 'pause')
  assert.equal(f.step(100_000, 34_000), 'send')
  // Turned off in Settings: never paused.
  const off = fallback({ enabled: false })
  off.step(0, 0); assert.equal(off.step(0, 60_000), 'send')
})
