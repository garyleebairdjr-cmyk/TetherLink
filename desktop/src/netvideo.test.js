import { test } from 'node:test'
import assert from 'node:assert/strict'
import { splitServers, iceServers, PUBLIC_STUN, pathOf, PATH_WORDS } from './netvideo.js'

test('servers are split, trimmed, deduplicated and capped', () => {
  assert.deepEqual(splitServers(' stun.example.test \n\nstun.example.test, 198.51.100.7:3478 '), ['stun.example.test', '198.51.100.7:3478'])
  assert.equal(splitServers('a\nb\nc\nd\ne\nf').length, 5)
})

test('nothing is used unless set, and local network only means no servers', () => {
  assert.deepEqual(iceServers({}, null).iceServers, [])
  assert.deepEqual(iceServers({ stun_servers: ['stun.example.test'], lan_only: true }, null).iceServers, [])
})

test('TURN goes in with its login, and relay-only needs a TURN server', () => {
  const r = iceServers({ stun_servers: ['stun:stun.example.test:3478'], turn_server: 'turn.example.test', relay_only: true }, { user: 'u', pass: 'CHANGE_ME' })
  assert.deepEqual(r.iceServers, [{ urls: 'stun:stun.example.test:3478' }, { urls: 'turn:turn.example.test?transport=udp', username: 'u', credential: 'CHANGE_ME' }])
  assert.equal(r.iceTransportPolicy, 'relay')
  assert.equal(iceServers({ relay_only: true }, null).iceTransportPolicy, 'all')
})

test('the path words follow the chosen pair', () => {
  assert.equal(pathOf('host', 'host', '192.168.1.20'), 'lan')
  assert.equal(pathOf('host', 'host', '3c2a8f.local'), 'lan', 'an mDNS name is on this network')
  assert.equal(pathOf('srflx', 'srflx', '203.0.113.9'), 'internet')
  assert.equal(pathOf('host', 'relay', '198.51.100.3'), 'relay')
  assert.equal(PATH_WORDS.lan, 'Connected over your Wi-Fi')
})

test('the public list names who runs each server', () => {
  assert.ok(PUBLIC_STUN.every((s) => s.host && s.by))
})
