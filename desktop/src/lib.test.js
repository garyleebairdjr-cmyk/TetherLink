import test from 'node:test'
import assert from 'node:assert/strict'
import { linkify, sendModes, speakerButton, dialable, findPeople, callKind } from './lib.js'

test('links are found and trailing punctuation is not part of them', () => {
  assert.deepEqual(linkify('see https://a.b/c?d=1, ok'), [{ text: 'see ' }, { url: 'https://a.b/c?d=1' }, { text: ', ok' }])
  assert.deepEqual(linkify('javascript:alert(1) <b>x</b>'), [{ text: 'javascript:alert(1) <b>x</b>' }])
})
test('SMS is never the hidden default when a reply route exists', () => {
  const t = { id: 1, sms: true, group: false }
  assert.equal(sendModes(t, [{ thread: 1, live: true }])[0].mode, 'reply')
  assert.deepEqual(sendModes(t, [{ thread: 2, live: true }]).map((m) => m.label), ['Send as SMS'])
})
test('group RCS chat without a route cannot be sent to', () => {
  assert.deepEqual(sendModes({ id: 1, sms: false, group: true }, []), [])
})
test('a real multi-person text thread says it is a group MMS', () => {
  assert.equal(sendModes({ id: 1, sms: true, group: true }, [])[0].label, 'Send as group MMS')
})

test('speaker button', () => {
  assert.equal(speakerButton({ state: 'active', speaker: false }).action, 'speaker.on')
  assert.equal(speakerButton({ state: 'active', speaker: true }).action, 'speaker.off')
  assert.equal(speakerButton({ state: 'ringing', speaker: false }), null)
  assert.equal(speakerButton({ state: 'active' }), null)
})

test('only plain numbers can be dialed', () => {
  assert.equal(dialable(' +1 (555) 010-0123 '), '+15550100123')
  for (const bad of ['', '*21*5550100#', '#31#5', '5550100,1', 'mom', '1', '1+2', '1234567890123456']) assert.equal(dialable(bad), null, bad)
})
test('people are found by name or by digits', () => {
  const rows = [{ name: 'Ana', number: '+1 555-0100' }, { name: '', number: '5550199' }]
  assert.deepEqual(findPeople(rows, 'an'), [rows[0]])
  assert.deepEqual(findPeople(rows, '555-01'), rows)
  assert.deepEqual(findPeople(rows, 'zed'), [])
  assert.deepEqual(findPeople(rows, ' '), rows)
})
test('call descriptions', () => {
  assert.equal(callKind({ type: 'missed', duration: 0 }), 'Missed')
  assert.equal(callKind({ type: 'outgoing', duration: 125 }), 'Outgoing · 2 min')
})
