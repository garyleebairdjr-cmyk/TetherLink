import test from 'node:test'
import assert from 'node:assert/strict'
import { linkify, sendModes, speakerButton } from './lib.js'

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
