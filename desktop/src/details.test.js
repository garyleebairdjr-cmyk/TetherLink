import { test } from 'node:test'
import assert from 'node:assert/strict'
import { details } from './details.js'

const stats = {
  rttMs: 42, lossIn: 0.05, lossOut: 0.004, bweKbps: 1800, jitterMs: 60, relay: '203.0.x.x:3478', frameE2ee: false,
  streams: [
    { dir: 'out', kind: 'camera', kbps: 900 }, { dir: 'out', kind: 'audio', kbps: 40 },
    { dir: 'in', kind: 'camera', kbps: 1100, loss: 0.05 }, { dir: 'in', kind: 'audio', kbps: 38, jitterMs: 3.4 },
  ],
}

test('a call through a relay in words and numbers', () => {
  const d = Object.fromEntries(details({ stats, path: 'relay', out: { cam: { w: 1280, h: 720, fps: 30 } }, inn: { cam: { w: 640, h: 360, fps: 29.5 } } }))
  assert.equal(d.Connection, 'Through a relay (203.0.x.x:3478)')
  assert.equal(d['Round trip'], '42 ms')
  assert.equal(d['Packets lost'], 'coming in 5.0%, going out 0.4%')
  assert.equal(d.Jitter, '3.4 ms; sound buffer 60 ms')
  assert.equal(d.Sending, '940 kbit/s (the connection allows 1.8 Mbit/s)')
  assert.equal(d.Receiving, '1.1 Mbit/s')
  assert.equal(d['Your camera'], '1280×720, 30 per second')
  assert.equal(d['Their camera'], '640×360, 29.5 per second')
  assert.equal(d['Their shared screen'], 'none')
  assert.match(d.Encryption, /DTLS-SRTP end to end/)
})

test('the relay address is shown only as the engine redacted it, and a paused camera says why', () => {
  const d = Object.fromEntries(details({ stats, path: 'lan', out: { paused: true }, viaServer: true }))
  assert.equal(d.Connection, 'Your local network, directly')
  assert.match(d['Your camera'], /paused/)
  assert.match(d.Encryption, /end to end with the call’s key/)
  // Before any statistics arrive.
  const e = Object.fromEntries(details({}))
  assert.equal(e['Round trip'], '–')
  assert.equal(e.Connection, 'Connecting')
})
