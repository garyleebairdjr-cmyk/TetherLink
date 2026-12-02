import { app, call, say, refresh } from './state.svelte.js'
import { indexPeople, numberKey } from './lib.js'

export const people = $state({ list: [], accounts: [], canEdit: false, loaded: false, error: '', selected: 0, edit: null, photos: {}, local: {} })
const index = $derived.by(() => indexPeople(people.list))
export const peopleIndex = () => index
export const byNumber = (n) => index.num.get(numberKey(n)) ?? null
export const byName = (n) => index.name.get((n ?? '').trim().toLowerCase()) ?? null

let building = [], waiting = new Map()
// The answer can arrive before the command returns its id.
const early = new Map()
export const loadContacts = () => app.status.via && call('contacts_get')
export async function loadLocal() { people.local = (await call('local_photos')) ?? people.local }

/** Sends one change and waits for the phone's answer. Returns the contact id, or undefined after telling the user. */
export async function change(kind, body) {
  const cid = await call('contact_change', { kind, change: body })
  if (!cid) return undefined
  const r = early.get(cid) ?? (await new Promise((done) => { waiting.set(cid, done); setTimeout(() => done(null), 30000) }))
  early.delete(cid)
  waiting.delete(cid)
  if (!r) { say('The phone did not answer. Check the contact before trying again.'); loadContacts(); return undefined }
  if (!r.ok) { say(r.error); if (/changed on the phone|no longer/.test(r.error)) loadContacts(); return undefined }
  return r.id
}
export function event(e) {
  if (e.t === 'contacts') {
    if (e.seq === 0) { building = []; people.accounts = e.accounts; people.canEdit = e.canEdit }
    building.push(...e.contacts)
    if (e.last) { people.list = building; people.loaded = true; people.error = e.error }
  }
  if (e.t === 'contacts.changed' && people.loaded) loadContacts()
  if (e.t === 'contact.result') { const done = waiting.get(e.cid); if (done) done(e); else early.set(e.cid, e) }
  if (e.t === 'contact.photo') { const k = asked.get(e.id); if (k) people.photos[k] = e.data ? 'data:image/jpeg;base64,' + e.data : ''; busy.delete(e.id); pump() }
  if (e.t === 'status') { busy.clear(); refresh().then(loadContacts) }
}

// Pictures are fetched a few at a time, only for people on screen.
const asked = new Map(), busy = new Set()
let queue = [], timer
const key = (c) => `${c.id}/${c.photo}`
function pump() {
  if (busy.size || !queue.length || !app.status.via) return
  const ids = queue.splice(0, 20)
  ids.forEach((i) => busy.add(i))
  call('contact_photos', { ids })
}
export function want(c) {
  if (!c?.photo || people.photos[key(c)] !== undefined || asked.get(c.id) === key(c)) return
  asked.set(c.id, key(c)); queue.push(c.id)
  clearTimeout(timer); timer = setTimeout(pump, 60)
}
/** Picture for a contact or number. A picture kept only on this computer wins. */
export function pictureOf(contact, number) {
  const nums = number ? [number] : (contact?.phones ?? []).map((p) => p.value)
  for (const n of nums) { const l = people.local[numberKey(n)]; if (l) return l }
  return contact?.photo ? people.photos[key(contact)] || '' : ''
}
let started = ''
export const unsaved = () => !!people.edit && JSON.stringify(people.edit) !== started
export function newContact(number = '', name = '', stay = false) {
  const [first = '', ...rest] = name.split(' ')
  people.edit = { id: 0, rev: '', first, last: rest.join(' '), company: '', starred: false, account: 0, phones: [{ ids: [], value: number, type: 'mobile', label: '' }], emails: [] }
  started = JSON.stringify(people.edit)
  people.selected = 0
  if (!stay) app.view = 'contacts'
  loadContacts()
}
export function editContact(c, extra = '') {
  const copy = (l) => l.map((v) => ({ ...v, ids: [...v.ids] }))
  people.edit = { id: c.id, rev: c.rev, first: c.first, last: c.last, company: c.company, starred: c.starred, phones: copy(c.phones.filter((p) => !p.ro)), emails: copy(c.emails.filter((p) => !p.ro)) }
  started = JSON.stringify(people.edit)
  if (extra) people.edit.phones.push({ ids: [], value: extra, type: 'mobile', label: '' })
  people.selected = c.id
}
export async function saveEdit(e = people.edit) {
  const tidy = (l) => l.filter((v) => v.value.trim()).map((v) => ({ ids: v.ids, value: v.value.trim(), type: v.type, label: v.label }))
  const acc = people.accounts[e.account ?? 0]
  const id = await change('save', { id: e.id, rev: e.rev, first: e.first, last: e.last, company: e.company, starred: e.starred, phones: tidy(e.phones), emails: tidy(e.emails), ...(e.id ? {} : { accountType: acc?.type ?? '', accountName: acc?.name ?? '' }) })
  if (id === undefined) return
  if (people.edit === e || e.id === people.edit?.id) people.edit = null
  people.selected = id
  say('Saved on your phone'); loadContacts()
}

/** The pop-up contact card for a contact, or for a number not in contacts yet. */
export const card = $state({ open: false })
export function openCard(contact, number = '', name = '') {
  const c = contact ?? (number ? byNumber(number) : byName(name))
  if (c) { people.edit = null; people.selected = c.id } else if (number) newContact(number, name, true)
  else return
  card.open = true
  loadContacts()
}
export async function closeCard(ask) {
  if (unsaved() && !(await ask('Discard the changes you have not saved?', 'Discard'))) return
  people.edit = null; card.open = false
}
/** The phone's own storage and the Google accounts, as places to copy or move contacts to. */
export function places() {
  const a = people.accounts
  return { phone: a.find((x) => x.label === 'This phone only') ?? null, google: a.filter((x) => x.type === 'com.google') }
}
/** Copies or moves one contact; returns the new id or undefined. */
export const transfer = (c, to, move) => change('copy', { id: c.id, rev: c.rev, accountType: to.type, accountName: to.name, move })
/** Waits for the phone's pictures of these contacts, for an export. Returns id -> base64 JPEG. */
export async function picturesOf(list, wait = 30000) {
  const withPhoto = list.filter((c) => c.photo)
  withPhoto.forEach(want)
  const t0 = Date.now()
  while (Date.now() - t0 < wait && withPhoto.some((c) => people.photos[`${c.id}/${c.photo}`] === undefined)) await new Promise((r) => setTimeout(r, 250))
  const out = {}
  for (const c of list) {
    const src = pictureOf(c)
    if (src?.startsWith('data:image/jpeg;base64,')) out[c.id] = src.slice(23)
  }
  return out
}
/** Opens a file as a picture. Location and other hidden details are dropped when it is redrawn. */
export async function openPicture(file) {
  if (!file?.type.startsWith('image/')) throw new Error('Choose a picture file.')
  if (file.size > 40e6) throw new Error('That picture is too large.')
  const url = await new Promise((ok, no) => { const r = new FileReader(); r.onload = () => ok(r.result); r.onerror = no; r.readAsDataURL(file) })
  const img = new Image()
  await new Promise((ok, no) => { img.onload = ok; img.onerror = () => no(new Error('That picture could not be opened.')); img.src = url })
  return img
}
/** A square JPEG. [zoom] 1 fits the short side; x and y (-1 to 1) move the view. */
export function crop(img, { zoom = 1, x = 0, y = 0 } = {}, size = 720) {
  const side = Math.min(img.naturalWidth, img.naturalHeight) / zoom
  const c = document.createElement('canvas'); c.width = c.height = size
  const g = c.getContext('2d'); g.fillStyle = '#fff'; g.fillRect(0, 0, size, size)
  g.drawImage(img, ((img.naturalWidth - side) / 2) * (1 + x), ((img.naturalHeight - side) / 2) * (1 + y), side, side, 0, 0, size, size)
  return c.toDataURL('image/jpeg', 0.88).split(',')[1]
}
/** where: 'phone' or 'computer'. */
export async function setPicture(c, data, where, reload = true) {
  if (where === 'phone') { const ok = (await change('photo', { id: c.id, rev: c.rev, data })) !== undefined; if (reload) loadContacts(); return ok }
  const keys = [...new Set(c.phones.map((p) => numberKey(p.value)).filter(Boolean))]
  if (!keys.length) { say('Add a phone number first, so the picture has something to belong to.'); return false }
  for (const k of keys) if ((await call('local_photo_set', { key: k, data })) === undefined) return false
  await loadLocal()
  return true
}
