import test from 'node:test'
import assert from 'node:assert/strict'
import { linkify, sendModes, speakerButton, dialable, findPeople, callKind, initials, formatPhone, clock, dayLabel, layout, numberKey, indexPeople, findContacts, matchPicture, contactProblem, osGuide, suggest } from './lib.js'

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

test('names, numbers and times', () => {
  assert.deepEqual(['Ana Lopez', 'ana', '+1 555', '', '🙂 Bo'].map(initials), ['AL', 'A', '', '', 'B'])
  assert.deepEqual(['+15550100123', '5550100123', '5550100', '88022', '+447700900123'].map(formatPhone), ['+1 (555) 010-0123', '(555) 010-0123', '555-0100', '88022', '+447700900123'])
  assert.equal(dialable(formatPhone('+15550100123')), '+15550100123')
  assert.deepEqual([clock(65000), clock(3661000), clock(-5)], ['1:05', '1:01:01', '0:00'])
  const now = new Date(2026, 2, 1, 9).getTime()
  assert.deepEqual([dayLabel(now, now), dayLabel(new Date(2026, 1, 28, 23).getTime(), now)], ['Today', 'Yesterday'])
})
test('messages are grouped by day and sender', () => {
  const t = new Date(2026, 2, 1, 9).getTime(), m = (date, sender) => ({ date, sender, out: false })
  assert.deepEqual(layout([m(t, 'a'), m(t + 1000, 'a'), m(t + 2000, 'b'), m(t + 864e5, 'b')]).map((r) => [r.day, r.first]), [[true, true], [false, false], [false, true], [true, true]])
})

test('contacts are matched by number or exact name, never when unsure', () => {
  const c = (name, ...n) => ({ name, company: '', phones: n.map((value) => ({ value })), emails: [] })
  const list = [c('Ana Lopez', '+1 (555) 010-0123'), c('Luis', '555-010-0199', '88022'), c('luis', '5550100155'), c('Mo', '555-010-0199')]
  const ix = indexPeople(list)
  assert.equal(numberKey('+15550100123'), numberKey('(555) 010-0123'))
  assert.equal(numberKey('12'), '')
  assert.equal(matchPicture('Ana_Lopez.JPG', ix), list[0])
  assert.equal(matchPicture('1-555-010-0123.png', ix), list[0])
  assert.equal(matchPicture('Luis.jpg', ix), null) // two people
  assert.equal(matchPicture('5550100199.jpg', ix), null) // shared number
  assert.equal(matchPicture('IMG_2041.jpg', ix), null)
  assert.deepEqual(findContacts(list, '0155'), [list[2]])
  assert.deepEqual(findContacts(list, 'ana'), [list[0]])
})
test('contact edits are checked before saving', () => {
  const e = (o) => ({ first: '', last: '', company: '', phones: [], emails: [], ...o })
  assert.equal(contactProblem(e({ first: 'Ana', phones: [{ value: '' }] })), '')
  assert.match(contactProblem(e({})), /name or a number/)
  assert.match(contactProblem(e({ phones: [{ value: 'call me' }] })), /not a phone/)
  assert.match(contactProblem(e({ emails: [{ value: 'x' }] })), /not an e-mail/)
})

test('every system has setup guidance', () => {
  for (const os of ['linux', 'windows', 'macos', 'other', undefined]) for (const k of ['name', 'bluetooth', 'wifi']) assert.ok(osGuide(os)[k])
})

test('recipients come from the address book, or a typed number', () => {
  const people = [{ id: 1, name: 'Ana Lopez', phones: [{ value: '+1 555-010-0123', type: 'mobile' }, { value: '5550100124', type: 'work' }] }, { id: 2, name: 'Bo', phones: [] }]
  assert.deepEqual(suggest(people, 'ana').map((s) => s.number), ['+1 555-010-0123', '5550100124'])
  assert.deepEqual(suggest(people, 'ana', [{ number: '5550100123' }]).map((s) => s.number), ['5550100124'])
  assert.deepEqual(suggest(people, '555 0199').map((s) => [s.number, s.label]), [['5550199', 'new number']])
  assert.equal(suggest(people, '0123').length, 1) // matches Ana, not a separate new number
  assert.deepEqual(suggest(people, ''), [])
})
