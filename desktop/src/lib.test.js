import test from 'node:test'
import assert from 'node:assert/strict'
import { linkify, sendModes, speakerButton, dialable, findPeople, callKind, initials, formatPhone, clock, dayLabel, layout, numberKey, indexPeople, findContacts, matchPicture, contactProblem, osGuide, suggest, findDuplicates, toVCard, toCSV, placeOf, notifLinks, ruleFor, withRule, afterLabel } from './lib.js'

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

const P = (o) => ({ id: 1, name: '', first: '', last: '', company: '', starred: false, editable: true, phones: [], emails: [], ...o })
test('duplicates: a shared number or the same full name, never just a first name', () => {
  const a = P({ id: 1, name: 'Ana Lopez', phones: [{ value: '+1 555-010-0123' }] })
  const b = P({ id: 2, name: 'Mom', phones: [{ value: '5550100123' }] })
  const c = P({ id: 3, name: 'ana  lopez' })
  const d = P({ id: 4, name: 'Luis' }), e = P({ id: 5, name: 'Luis' })
  const f = P({ id: 6, name: 'Ro Only', phones: [{ value: '5550100123' }], editable: false })
  assert.deepEqual(findDuplicates([a, b, c, d, e, f]).map((g) => g.map((x) => x.id)), [[1, 2, 3]])
})
test('vCard export is escaped and folded', () => {
  const v = toVCard([P({ id: 7, name: 'Lo; Ana', first: 'Ana', last: 'Lo; Jr', company: 'A, B', starred: true, phones: [{ value: '+15550100123', type: 'mobile' }], emails: [{ value: 'a@b.c', type: 'work' }] })], { 7: 'x'.repeat(200) })
  assert.match(v, /^BEGIN:VCARD\r\nVERSION:3.0\r\nN:Lo\\; Jr;Ana;;;\r\nFN:Lo\\; Ana\r\nORG:A\\, B\r\nTEL;TYPE=CELL:\+15550100123\r\n/)
  assert.ok(v.split('\r\n').every((l) => new TextEncoder().encode(l).length <= 75))
  assert.ok(v.includes('\r\n x'))
  assert.ok(v.endsWith('END:VCARD\r\n'))
})
test('CSV export quotes, and does not let a cell become a formula', () => {
  const c = toCSV([P({ name: 'A "B", C', phones: [{ value: '+1555', type: 'mobile' }, { value: '2', type: 'custom', label: 'Boat' }], company: '=HYPERLINK("x")', where: [{ label: 'Google' }] })])
  const [head, row] = c.slice(1).trim().split('\r\n')
  assert.equal(head.split(',').length, 12) // 6 + 2 phones x 2 + 1 e-mail x 2
  assert.ok(row.startsWith('"A ""B"", C"'))
  assert.ok(row.includes(`"'=HYPERLINK(""x"")"`))
  assert.ok(row.includes(',"+1555",') || row.includes(',+1555,'))
  assert.ok(row.includes('Boat,2'))
})
test('places', () => {
  assert.deepEqual([{ type: 'com.google', label: 'Google' }, { type: 'vnd.sec.contact.phone', label: 'This phone only' }, { type: 'com.whatsapp', label: 'WhatsApp' }].map(placeOf), ['google', 'phone', 'other'])
})

test('notifications link to their chat, a new text, a call back or the phone', () => {
  const threads = [{ id: 4, title: 'Ana', addresses: ['+1 555 010 0101'], group: false }, { id: 9, title: 'Family', addresses: ['1', '2'], group: true }]
  const gm = 'com.google.android.apps.messaging'
  const to = (n, numberOf) => notifLinks(n, threads, numberOf).map((l) => [l.to, l.thread ?? l.number ?? ''])
  assert.deepEqual(to({ pkg: gm, thread: 9, kind: 'messages', open: true }), [['chat', 9], ['phone', '']])
  assert.deepEqual(to({ pkg: gm, thread: null, number: '5550100101', kind: 'messages' }), [['chat', 4]])
  assert.deepEqual(to({ pkg: gm, thread: null, title: 'Family', kind: 'messages' }), [['chat', 9]])
  assert.deepEqual(to({ pkg: gm, thread: null, number: '+15550109999', kind: 'messages' }), [['text', '+15550109999']])
  assert.deepEqual(to({ pkg: 'com.google.android.dialer', title: 'Missed call', text: 'Ana', kind: 'calls' }, (n) => (n === 'Ana' ? '5550100101' : '')), [['call', '5550100101'], ['chat', 4]])
  assert.deepEqual(to({ pkg: 'com.google.android.dialer', title: 'Missed call', text: 'Unknown', kind: 'calls' }), [['calls', '']])
  assert.deepEqual(to({ pkg: 'com.whatsapp', title: 'Bo', number: '+15550102222', kind: 'messages', open: true }), [['text', '+15550102222'], ['phone', '']])
  assert.deepEqual(to({ pkg: 'com.shop', title: 'Sale', kind: 'promotions', open: false }), [])
})
test('auto-dismiss rules: most specific wins, one per app and kind', () => {
  const rules = [{ kind: 'promotions', pkg: '', after: 0 }, { kind: '', pkg: 'com.shop', after: -1 }]
  assert.equal(ruleFor(rules, 'com.any', 'promotions').after, 0)
  assert.equal(ruleFor(rules, 'com.shop', 'promotions').after, -1)
  assert.equal(ruleFor(rules, 'com.any', 'news'), null)
  assert.deepEqual(withRule(rules, { kind: 'promotions', after: 60 }).map((r) => r.after), [-1, 60])
  assert.deepEqual(withRule(rules, { pkg: 'com.shop', after: null }), [rules[0]])
  assert.equal(afterLabel(15), 'After 15 min')
  assert.equal(afterLabel(30), 'After 30 min')
})
