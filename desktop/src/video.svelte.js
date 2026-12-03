// Video calls with other Tether Link installs: contacts, pairing, and the call itself.
// On Linux the network side runs in the app (str0m) and sound never enters the webview: here we
// only capture the camera, encode it with WebCodecs (VP8), and draw what the other side sends.
// On Windows and macOS the webview's own WebRTC does everything ("browser" engine; compiles, not tested).
import { invoke, demo } from './backend.js'
import { say, confirm, call } from './state.svelte.js'
import { startShare, stopShare, fitShare, shareWords, drawFakeScreen } from './share.js'
import { iceServers, pathOf, PATH_WORDS } from './netvideo.js'
import { budget as shareOut, fallback } from './adapt.js'

export const vc = $state({
  info: null, contacts: [], log: [], loaded: false,
  /** The current call: { room, fp, name, kind, outgoing, phase, words, since, mic, cam, audioOnly, remote, path, hold, connectMs } */
  call: null,
  /** A call ringing here: { room, fp, name, kind } */
  incoming: null,
  /** Pairing in progress: { qr, link, addrs, code, name, busy, nearby, error } */
  pair: null,
  devices: { cams: [], cam: '' },
  /** The group call this computer is in, as the app reports it: { conf, host, isHost, members, legs: {fp: room}, waiting, locked, … } */
  conf: null,
  /** Each leg of a group call, by room: { leg, fp, connected, remote: {cam, mic}, share, viewing, note, noteAt, stats, path, bps } */
  legs: {},
  /** In-call chat, this call only (never stored unless the user saves it): { from, name, text, ts, mine } */
  chat: [],
  unread: 0,
  /** Raised hands, by fingerprint. */
  hands: {},
  /** Who is talking: fingerprint of the loudest person, and levels by fingerprint. */
  speaking: '',
  /** Joining someone's group call with a link: { state, words } */
  joining: null,
  /** A fifth person was refused in a call without a group-call server. */
  meshFull: false,
  /** Join and leave sounds in group calls (this computer only). */
  groupSounds: (globalThis.localStorage?.getItem('tl.groupSounds') ?? '1') === '1',
})
/** The number of each leg's media in the app (from 'vcall.leg.id'), by room. */
const legIds = {}


export async function loadVideo() {
  vc.info = (await call('vc_info')) ?? vc.info
  vc.contacts = (await call('vc_contacts')) ?? []
  vc.log = (await call('vc_calls')) ?? []
  vc.loaded = true
}

// ---------- pairing ----------
export async function pairOpen() {
  const r = await call('vc_pair_open')
  if (r) vc.pair = { ...r, code: null, name: '', busy: '', nearby: null, error: '' }
}
export function pairClose() { vc.pair = null; invoke('vc_pair_close').catch(() => {}) }
export async function pairWith(how, value) {
  if (!vc.pair) vc.pair = { code: null, name: '', busy: '', nearby: null, error: '' }
  vc.pair.busy = how; vc.pair.error = ''
  try {
    const name = await (how === 'link' ? invoke('vc_pair_link', { text: value }) : invoke('vc_pair_code', { addr: value }))
    say(`${name} is now a contact.`); pairClose(); loadVideo()
  } catch (e) {
    if (vc.pair) { vc.pair.busy = ''; vc.pair.code = null; vc.pair.error = String(e) }
  }
}
export async function findNearby() {
  if (!vc.pair) return
  vc.pair.nearby = 'looking'
  const r = await call('vc_nearby')
  if (vc.pair) vc.pair.nearby = r ?? []
}
export function codeAnswer(yes) {
  invoke('vc_pair_answer', { yes })
  if (vc.pair) vc.pair.code = yes ? { ...vc.pair.code, sent: true } : null
}
export async function rename(fp, name) { await call('vc_rename', { fp, name }); loadVideo() }
export async function setVerified(fp, yes) { await call('vc_verify', { fp, yes }); loadVideo() }
export async function removeContact(c) {
  if (await confirm(`Remove ${c.name}? You can no longer call each other until you pair again.`, 'Remove')) { await call('vc_remove', { fp: c.fp }); loadVideo() }
}

// ---------- calls ----------
const PHASE_WORDS = { connecting: 'Connecting…', ringing: 'Ringing…', answering: 'Connecting…', connected: 'Connected', reconnecting: 'Reconnecting…' }
export async function startCall(c, kind = 'video') {
  if (vc.call) return say('You are already in a call.')
  vc.call = newCall({ room: '', fp: c.fp, name: c.name, kind, outgoing: true, phase: 'connecting' })
  const room = await invoke('vc_call', { fp: c.fp, kind }).catch((e) => { vc.call = null; say(String(e)); return null })
  if (room && vc.call) { vc.call.room = room; media.prepare(vc.call) }
}
function newCall(x) {
  const cam = x.kind === 'video' && (vc.info?.startCamera ?? true)
  return { words: PHASE_WORDS[x.phase], since: 0, mic: true, cam, audioOnly: x.kind !== 'video', remote: { cam: x.kind === 'video', mic: true }, path: '', hold: false, stats: null,
    // Screen sharing: ours ('off', 'asking', 'on') and theirs ('none', 'asking', 'on', 'cancelled', 'off', 'paused').
    share: { mine: 'off', remote: 'none', note: '', noteAt: 0, viewing: true }, ...x }
}
export async function acceptCall(audioOnly = false) {
  const i = vc.incoming
  if (!i) return
  stopRing(); vc.incoming = null
  vc.call = newCall({ ...i, outgoing: false, phase: 'answering', kind: audioOnly ? 'audio' : i.kind, group: !!i.conf, name: i.conf ? 'Group call' : i.name })
  if (audioOnly) vc.call.cam = false
  media.prepare(vc.call)
  await invoke('vc_accept', { room: i.room, audioOnly }).catch((e) => { say(String(e)); endLocal() })
}
export function declineCall() {
  const i = vc.incoming
  stopRing(); vc.incoming = null
  if (i) invoke('vc_decline', { room: i.room }).catch(() => {})
}
export function hangUp() {
  const c = vc.call
  if (c?.group || vc.conf) invoke('vc_conf_leave').catch(() => {})
  else if (c?.room) invoke('vc_hangup', { room: c.room }).catch(() => {})
  endLocal()
}
function endLocal() {
  if (shareStream || vc.call?.share?.mine === 'on') { shareStream?.getTracks?.().forEach((t) => t.stop()); shareStream = null; invoke('vc_sharing', { on: false }).catch(() => {}) }
  media.stop(); vc.call = null
  vc.conf = null; vc.legs = {}; vc.chat = []; vc.unread = 0; vc.hands = {}; vc.speaking = ''; vc.meshFull = false
  clearInterval(levelTimer); levelTimer = null
}
/** Call state, camera, microphone and sharing go to every leg in a group call. */
function sendAll(body) {
  const c = vc.call
  if (c?.group) return invoke('vc_extra_all', { body }).catch(() => {})
  if (c?.room) return invoke('vc_extra', { room: c.room, body }).catch(() => {})
}

// ---------- group calls ----------
let levelTimer = null
/** Starts a group call hosted here; with `fromRoom`, the call in progress becomes part of it. */
export async function startGroup(fromRoom = null) {
  if (vc.info?.engine === 'browser') return say('Group calls are not available on this system yet: only on Linux and Android.')
  if ((await call('vc_conf_start', { room: fromRoom })) === undefined) return
  applyConf(await call('vc_conf_state'))
}
export async function inviteToGroup(fp) {
  try { await invoke('vc_conf_invite', { fp }) } catch (e) { full(e); say(String(e)) }
}
/** A fifth person was refused: offer the group-call server, if one is set. */
function full(e) { if (/4 people/.test(String(e))) vc.meshFull = true }
/** The host moves the call to the group-call server (Settings > Connection). */
export async function useServer() {
  try { await invoke('vc_conf_use_sfu'); vc.meshFull = false; say('Moving the call to the group-call server…') } catch (e) { say(String(e)) }
}
export const makeLink = (minutes) => call('vc_conf_link', { minutes })
export const revokeLinks = (id = null) => call('vc_conf_revoke', { id })
export async function admit(fp, yes) {
  try { await invoke('vc_conf_admit', { fp, yes }) } catch (e) { full(e); say(String(e)) }
}
export async function removeMember(m) {
  if (await confirm(`Remove ${m.name} from the call? They cannot come back with the same link.`, 'Remove')) call('vc_conf_remove', { fp: m.fp })
}
export const lockRoom = (on) => call('vc_conf_lock', { on })
export const setWaitingRoom = (on) => call('vc_conf_waiting_room', { on })
export async function muteEveryone() { if ((await call('vc_conf_mute_all')) !== undefined) say('Everyone was asked to mute. They can unmute themselves.') }
export async function endForAll() {
  if (!(await confirm('End the call for everyone?', 'End for everyone'))) return
  await call('vc_conf_end'); endLocal()
}
export async function sendChat(text) {
  const t = text.trim()
  if (!t) return true
  try { await invoke('vc_chat', { text: t }) } catch (e) { say(String(e)); return false }
  vc.chat.push({ from: vc.conf?.me ?? '', name: 'You', text: t, ts: Date.now(), mine: true })
  return true
}
/** The chat as a text file, only when the user asks; the app keeps nothing after the call. */
export function saveChat() {
  const lines = vc.chat.map((m) => `[${new Date(m.ts).toLocaleTimeString()}] ${m.name}: ${m.text}`).join('\n')
  const a = document.createElement('a')
  a.href = URL.createObjectURL(new Blob([lines + '\n'], { type: 'text/plain' }))
  a.download = `Tether Link call chat ${new Date().toISOString().slice(0, 16).replace('T', ' ')}.txt`
  a.click(); setTimeout(() => URL.revokeObjectURL(a.href), 1000)
}
export function raiseHand(up) {
  if (vc.conf?.me) vc.hands[vc.conf.me] = up
  invoke('vc_conf_hand', { up }).catch(() => {})
}
export async function joinWithLink(link, name) {
  if (vc.info?.engine === 'browser') return say('Group calls are not available on this system yet: only on Linux and Android.')
  vc.joining = { state: 'knocking', words: 'Reaching the host…' }
  try { await invoke('vc_conf_join', { link, name }) } catch (e) { vc.joining = { state: 'refused', words: String(e) } }
}
export function cancelJoin() { invoke('vc_conf_leave').catch(() => {}); vc.joining = null }
/** One person's volume on this computer only (0 = muted here). */
export function setVolume(fp, gain) {
  const l = Object.values(vc.legs).find((x) => x.fp === fp)
  if (!l) return
  l.gain = gain
  if (l.leg != null) invoke('vc_volume', { leg: l.leg, gain }).catch(() => {})
}
export function setGroupSounds(on) { vc.groupSounds = on; globalThis.localStorage?.setItem('tl.groupSounds', on ? '1' : '0') }
/** A short rising (someone joined) or falling (someone left) pair of tones, made here. */
function chime(up) {
  try {
    const cx = new AudioContext(), t = cx.currentTime
    const fs = up ? [523, 784] : [784, 523]
    fs.forEach((f, i) => {
      const o = cx.createOscillator(), g = cx.createGain()
      o.frequency.value = f; g.gain.setValueAtTime(0, t + i * 0.12); g.gain.linearRampToValueAtTime(0.08, t + i * 0.12 + 0.02); g.gain.linearRampToValueAtTime(0, t + i * 0.12 + 0.11)
      o.connect(g).connect(cx.destination); o.start(t + i * 0.12); o.stop(t + i * 0.12 + 0.12)
    })
    setTimeout(() => cx.close().catch(() => {}), 600)
  } catch { /* no sound */ }
}
function newLeg(fp, room) {
  return { leg: legIds[room], fp, connected: false, remote: { cam: true, mic: true }, share: 'none', viewing: true, note: '', noteAt: 0, stats: null, path: '', gain: 1 }
}
/** The app's view of the group call changed. */
function applyConf(st) {
  const before = vc.conf
  if (!st) {
    if (vc.conf || vc.call?.group) { vc.conf = null; if (vc.call?.group) endLocal() }
    return
  }
  vc.conf = st
  vc.joining = null
  const rooms = new Set(Object.values(st.legs ?? {}))
  for (const [fp, room] of Object.entries(st.legs ?? {})) {
    if (vc.legs[room]) continue
    const l = (vc.legs[room] = newLeg(fp, room))
    // A two-person call that became a group call: its leg is already up.
    if (vc.call && !vc.call.group && vc.call.room === room) { l.connected = vc.call.phase === 'connected'; l.remote = { ...vc.call.remote } }
  }
  for (const room of Object.keys(vc.legs)) if (!rooms.has(room)) { media.legGone(vc.legs[room].leg); delete vc.legs[room] }
  if (!vc.call) {
    vc.call = newCall({ room: '', fp: '', name: 'Group call', kind: 'video', outgoing: true, phase: 'connecting', group: true })
    media.prepare(vc.call)
  } else if (!vc.call.group) {
    vc.call.group = true; vc.call.name = 'Group call'
  }
  if (Object.values(vc.legs).some((l) => l.connected) && vc.call.phase !== 'connected') { vc.call.phase = 'connected'; vc.call.since ||= Date.now() }
  if (before && vc.groupSounds) {
    const n0 = before.members.length, n1 = st.members.length
    if (n1 > n0) chime(true); else if (n1 < n0) chime(false)
  }
  if (!levelTimer) levelTimer = setInterval(pollLevels, 300)
}
let speakingSince = 0
async function pollLevels() {
  if (!vc.call?.group) return
  const lv = await invoke('vc_levels').catch(() => null)
  if (!lv) return
  let best = '', db = -45
  for (const l of Object.values(vc.legs)) { const v = lv[String(l.leg)]; if (v != null && v > db) { db = v; best = l.fp } }
  // Hold the highlight a moment, so it does not flicker between people.
  if (best && best !== vc.speaking) { vc.speaking = best; speakingSince = Date.now() }
  else if (!best && Date.now() - speakingSince > 1500) vc.speaking = ''
}
/** Events that belong to a group call. Returns true when handled. */
function groupEvent(e) {
  const t = e.t
  switch (t) {
    case 'vconf': applyConf(e.state); return true
    case 'vconf.ended': say(e.words); if (vc.call?.group || vc.conf) endLocal(); return true
    case 'vconf.chat': vc.chat.push({ from: e.from, name: e.name, text: e.text, ts: e.ts, mine: false }); vc.unread++; return true
    case 'vconf.hand': vc.hands[e.from] = e.up; return true
    case 'vconf.muteall': if (vc.call) setMic(false); say(e.words); return true
    case 'vconf.knock': say(`${e.name} is waiting to join. Open People to let them in.`); if (vc.groupSounds) chime(true); return true
    case 'vconf.note': say(e.words); return true
    case 'vconf.sfu': say(e.words); return true
    case 'vconf.join': if (vc.joining || e.state !== 'cancelled') vc.joining = { state: e.state, words: e.words }; return true
  }
  const l = vc.legs[e.room]
  if (!l && !(e.conf && t.startsWith('vcall'))) return false
  if (!vc.call?.group && !l) return false
  switch (t) {
    case 'vcall.media':
      if (l) l.connected = true
      if (vc.call && vc.call.phase !== 'connected') { vc.call.phase = 'connected'; vc.call.words = 'Connected'; vc.call.since ||= Date.now(); vc.call.connectMs = e.connectMs }
      media.connected()
      // Tell the newcomer whether our camera and microphone are on.
      if (vc.call) invoke('vc_extra', { room: e.room, body: { t: 'video.state', camera: vc.call.cam, mic: vc.call.mic } }).catch(() => {})
      break
    case 'vcall.state': if (l) l.remote = { cam: e.camera !== false, mic: e.mic !== false, slow: !!e.slow }; break
    case 'vcall.share':
      if (!l) break
      if (e.state === 'on') { l.share = 'on'; l.viewing = true; l.note = '' }
      else { if (l.share === 'on') media.e.remoteShareGone?.(l.leg); l.share = e.state; l.note = shareWords(e.state, nameOf(l.fp)); l.noteAt = Date.now() }
      break
    case 'vcall.stats': if (l) l.stats = e; break
    case 'vcall.path': if (l) { l.path = e.words; l.pathKind = e.path } break
    case 'vcall.bitrate': media.bitrate(e.bps, e.leg); break
    case 'vcall.keyframe': media.keyframe(!!e.screen); break
    case 'vcall.ended': if (l) { media.legGone(l.leg); delete vc.legs[e.room] } break
    case 'vcall.problem': case 'vcall.note': break
    default: break
  }
  return true
}
/** A member's name, from the group call's list. */
export function nameOf(fp) {
  return vc.conf?.members?.find((m) => m.fp === fp)?.name ?? vc.contacts.find((c) => c.fp === fp)?.name ?? 'Someone'
}

// ---------- screen sharing ----------
let shareStream = null
/** Share screen / Stop sharing. The system's picker chooses what is shared, or cancels. */
export async function toggleShare() {
  const c = vc.call
  if (!c || c.phase !== 'connected' || c.share.mine === 'asking') return
  if (c.share.mine === 'on') return endShare()
  if (!media.e.shareStart) return say('Screen sharing is not available here.')
  const info = await call('vc_info')
  if (info) vc.info = info
  const cfg = { fps: vc.info?.share?.fps ?? 15, maxRes: vc.info?.share?.maxRes ?? 1080, cursor: vc.info?.share?.cursor ?? true }
  const room = c.room
  c.share.mine = 'asking'
  const send = (body) => sendAll(body)
  let r
  try { r = await media.e.shareStart(cfg, send) } catch (e) { r = { ok: false, error: String(e?.message || e) } }
  if (vc.call?.room !== room) { if (r.ok) { media.e.shareStop?.(); r.stream?.getTracks?.().forEach((t) => t.stop()) } return }
  if (r.ok) {
    shareStream = r.stream; vc.call.share.mine = 'on'
    invoke('vc_sharing', { on: true }).catch(() => {})
  } else {
    vc.call.share.mine = 'off'
    say(r.cancelled ? 'Screen sharing was cancelled. Nothing was shared.' : `Screen sharing could not start: ${r.error}`)
  }
}
/** Stop sharing (from the call, the bar above other windows, the tray, or the system). */
export function endShare() {
  const c = vc.call
  if (!shareStream && c?.share.mine !== 'on') return
  media.e.shareStop?.()
  stopShare({ stream: shareStream, send: (body) => { if (c) sendAll(body) } })
  shareStream = null
  invoke('vc_sharing', { on: false }).catch(() => {})
  if (c) c.share.mine = 'off'
}
export function setMic(on) {
  if (!vc.call) return
  vc.call.mic = on
  media.mic(on && !vc.call.hold)
  sendState()
}
export function setCam(on) {
  if (!vc.call) return
  vc.call.cam = on
  media.camera(on)
  sendState()
}
function sendState() {
  const c = vc.call
  if (c) sendAll({ t: 'video.state', camera: c.cam && !c.slow, mic: c.mic, slow: !!c.slow })
}
/** The connection became too slow for pictures (or has room again): say so here and there. */
function slowNote(on) {
  const c = vc.call
  if (!c || c.slow === on) return
  c.slow = on
  if (c.cam) say(on ? 'Your camera is paused: the connection is too slow for pictures. Sound continues.' : 'Your camera is back on.')
  sendState()
}
export async function pickCamera(id) {
  vc.devices.cam = id
  if (vc.call?.cam) { media.camera(false); media.camera(true) }
}
export async function listCameras() {
  try {
    const all = await navigator.mediaDevices.enumerateDevices()
    vc.devices.cams = all.filter((d) => d.kind === 'videoinput').map((d, i) => ({ id: d.deviceId, label: d.label || `Camera ${i + 1}` }))
  } catch { vc.devices.cams = [] }
}

// ---------- events from the app ----------
export function videoEvent(e) {
  const t = e.t ?? ''
  if (!t.startsWith('vcall') && !t.startsWith('vpair') && !t.startsWith('vconf') && t !== 'vcontacts') return
  if (t === 'vcall.leg.id') { legIds[e.room] = e.leg; if (vc.legs[e.room]) vc.legs[e.room].leg = e.leg; return }
  if (t !== 'vcall.incoming' && groupEvent(e)) return
  const mine = (x) => vc.call && !vc.call.group && (!vc.call.room || vc.call.room === x.room)
  switch (t) {
    case 'vcontacts': loadVideo(); break
    case 'vpair.code': if (vc.pair) vc.pair.code = { code: e.code, name: e.name }; else vc.pair = { code: { code: e.code, name: e.name }, busy: 'code', error: '' }; break
    case 'vpair.done': say(`${e.name} is now a contact.`); if (vc.pair && !vc.pair.busy) pairClose(); loadVideo(); break
    case 'vpair.ended': if (vc.pair?.code) { vc.pair.code = null; vc.pair.error = 'Pairing did not finish. The codes must match and both people must confirm.' } break
    case 'vcall.progress': if (mine(e)) { vc.call.room = e.room; vc.call.phase = e.state; vc.call.words = PHASE_WORDS[e.state] } break
    case 'vcall.incoming':
      if (vc.call || vc.incoming) break // the app answers "busy" itself only when it knows; one at a time here
      vc.incoming = { room: e.room, fp: e.fp, name: e.name, kind: e.kind, conf: e.conf ?? null }
      startRing()
      break
    case 'vcall.answer.ui': if (vc.incoming?.room === e.room) { if (e.how === 'decline') declineCall(); else acceptCall(e.how === 'audio') } break
    case 'vcall.accepted':
      if (mine(e)) {
        vc.call.phase = 'answering'; vc.call.words = 'Connecting…'
        if (e.audioOnly) vc.call.remote.cam = false
        // Browser engine: the caller makes its offer now. The Linux engine does it in the app.
        media.e.offer?.(vc.call)
      }
      break
    case 'vcall.media': if (mine(e)) { vc.call.phase = 'connected'; vc.call.words = 'Connected'; vc.call.since = Date.now(); vc.call.connectMs = e.connectMs; media.connected() } break
    case 'vcall.path': if (mine(e)) { vc.call.path = e.words; vc.call.pathKind = e.path } break
    // A STUN or TURN server that did not work; the call may still connect another way.
    case 'vcall.note': if (mine(e)) say(e.words); break
    case 'vcall.net': if (mine(e)) { vc.call.words = e.words; vc.call.phase = e.words.startsWith('Reconnecting') ? 'reconnecting' : vc.call.phase } break
    case 'vcall.stats': if (mine(e)) { vc.call.stats = e; if (vc.call.phase === 'reconnecting' && e.rttMs != null) { vc.call.phase = 'connected'; vc.call.words = 'Connected' } } break
    case 'vcall.keyframe': media.keyframe(!!e.screen); break
    case 'vcall.share.stop': endShare(); break
    case 'vcall.share':
      if (mine(e)) {
        const sh = vc.call.share
        counts.shareStates.push(e.state)
        if (e.state === 'on') {
          sh.remote = 'on'; sh.viewing = true; sh.note = ''
          counts.session = { at: performance.now(), shown: counts.shareShown }
        } else {
          if (sh.remote === 'on') { media.e.remoteShareGone?.(); if ((surfaces.share?.width ?? 2) <= 2) counts.cleared = (counts.cleared ?? 0) + 1 }
          if (counts.session) { counts.shareSessions.push({ frames: counts.shareShown - counts.session.shown, secs: (performance.now() - counts.session.at) / 1000 }); counts.session = null }
          sh.remote = e.state; sh.note = shareWords(e.state, vc.call.name); sh.noteAt = Date.now()
        }
      }
      break
    case 'vcall.bitrate': media.bitrate(e.bps, e.leg); break
    case 'vcall.state': if (mine(e)) vc.call.remote = { cam: e.camera !== false, mic: e.mic !== false, slow: !!e.slow }; break
    case 'vcall.hold': if (vc.call) { vc.call.hold = e.on; media.mic(vc.call.mic && !e.on); vc.call.words = e.on ? 'On hold during a phone call' : 'Connected' } break
    case 'vcall.problem': say(e.words); break
    case 'vcall.offer': case 'vcall.answer': case 'vcall.ice': media.signal(e); break
    case 'vcall.ended':
      if (vc.incoming?.room === e.room) { stopRing(); vc.incoming = null; say(`Missed call from ${vc.contacts.find((c) => c.fp === e.fp)?.name ?? 'a contact'}`) }
      if (mine(e)) { if (e.reason !== 'hangup' || !vc.call.since) say(e.words); else say(`Call ended · ${duration(e.secs)}`); endLocal() }
      loadVideo()
      break
  }
}
export function duration(s) {
  s = Math.max(0, Math.floor(s))
  const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60), x = String(s % 60).padStart(2, '0')
  return h ? `${h}:${String(m).padStart(2, '0')}:${x}` : `${m}:${x}`
}

// ---------- ring: a soft two-tone made here, never a recording ----------
let ringCtx, ringTimer
function startRing() {
  stopRing()
  try {
    ringCtx = new AudioContext()
    const beep = () => {
      const t = ringCtx.currentTime
      for (const [f, at] of [[660, 0], [880, 0.35]]) {
        const o = ringCtx.createOscillator(), g = ringCtx.createGain()
        o.frequency.value = f; g.gain.setValueAtTime(0, t + at); g.gain.linearRampToValueAtTime(0.12, t + at + 0.03); g.gain.linearRampToValueAtTime(0, t + at + 0.3)
        o.connect(g).connect(ringCtx.destination); o.start(t + at); o.stop(t + at + 0.32)
      }
    }
    beep(); ringTimer = setInterval(beep, 2500)
  } catch { /* no sound: the screen still flashes */ }
}
function stopRing() { clearInterval(ringTimer); ringCtx?.close().catch(() => {}); ringCtx = null }

// ---------- media ----------
// Elements the call screen gives us: where to draw the other side, our own picture, and a share.
export const surfaces = { remote: null, self: null, share: null, remoteVideo: null, selfVideo: null, shareVideo: null, tiles: {} }
/** Counters for the self-test and the Devices panel. */
export const counts = { sent: 0, shown: 0, delays: [], shareSent: 0, shareShown: 0, shareDelays: [], shareStates: [], shareSessions: [], session: null }
// The test pattern carries the time it was drawn in 32 black or white blocks, so the other copy
// on this computer can measure how late each picture arrives (same clock).
const BLOCK = 24
function stampTime(cx, ms) {
  const v = Math.floor(ms) % 2 ** 32
  for (let i = 0; i < 32; i++) { cx.fillStyle = (v >>> (31 - i)) & 1 ? '#fff' : '#000'; cx.fillRect(i * BLOCK, 0, BLOCK, BLOCK) }
}
function readTime(cx) {
  const d = cx.getImageData(0, 0, 32 * BLOCK, BLOCK).data
  let v = 0
  for (let i = 0; i < 32; i++) { const at = ((BLOCK >> 1) * 32 * BLOCK + i * BLOCK + (BLOCK >> 1)) * 4; v = (v * 2) + (d[at] > 127 ? 1 : 0) }
  return v
}
const SIZES = { 360: [640, 360], 540: [960, 540], 720: [1280, 720], 1080: [1920, 1080] }
/** Self-test only: the next share's system picker is "cancelled". */
let cancelNextPick = false

/** A decoder for one incoming track that draws into the canvas `target()` gives. */
function drawer(screen, target, measure, leg) {
  let dec = null, haveKey = false, asked = 0, w = 0, h = 0, n = 0, at = performance.now(), fps = 0
  function fresh() {
    try { dec?.close() } catch { /* closed */ }
    haveKey = false
    dec = new VideoDecoder({
      output: (frame) => {
        const r = target()
        if (r) {
          if (r.width !== frame.displayWidth || r.height !== frame.displayHeight) { r.width = frame.displayWidth; r.height = frame.displayHeight }
          const rc = r.getContext('2d', { willReadFrequently: !!vc.info?.selftest })
          rc.drawImage(frame, 0, 0)
          if (vc.info?.selftest && frame.displayWidth >= 32 * BLOCK) measure(Date.now() % 2 ** 32 - readTime(rc))
        }
        if (screen) counts.shareShown++; else counts.shown++
        w = frame.displayWidth; h = frame.displayHeight; n++
        frame.close()
      },
      error: () => { invoke('vc_keyframe', { screen, leg }).catch(() => {}); setTimeout(fresh) },
    })
    dec.configure({ codec: 'vp8', optimizeForLatency: true })
  }
  return {
    fresh,
    take(key, ts, data) {
      if (!dec || dec.state !== 'configured') return
      if (!haveKey && !key) {
        // A picture can only start at a keyframe; a screen encoder sends one only when asked.
        if (performance.now() - asked > 1000) { asked = performance.now(); invoke('vc_keyframe', { screen, leg }).catch(() => {}) }
        return
      }
      haveKey = true
      try { dec.decode(new EncodedVideoChunk({ type: key ? 'key' : 'delta', timestamp: ts, data })) } catch { invoke('vc_keyframe', { screen, leg }).catch(() => {}); fresh() }
    },
    /** Size and pictures per second shown, for the call details panel. */
    info() {
      const now = performance.now(), secs = (now - at) / 1000
      if (secs >= 1) { fps = Math.round(n / secs * 10) / 10; n = 0; at = now }
      return n || fps ? { w, h, fps } : null
    },
    /** The other side stopped: forget the last picture so it can never stay on screen. */
    clear() { const r = target(); if (r) { r.width = 2; r.height = 2 } haveKey = false },
    close() { try { dec?.close() } catch { /* closed */ } dec = null },
  }
}

/** One VP8 encoder (WebCodecs) whose frames go to the app on the camera or the screen track. */
function encoder(screen) {
  // `owed`: bits put out beyond what the rate allows so far (a leaky bucket). VP8 encoders
  // overshoot their target, keyframes most of all; past half a second's worth, pictures are
  // skipped until it drains, so a slow link gets fewer pictures instead of a growing queue.
  let enc = null, conf = null, wantKey = true, lastConf = 0, owed = 0, drained = performance.now()
  return {
    get ready() { return !!enc && enc.encodeQueueSize <= 2 },
    configure(c) {
      conf = c
      if (!enc) {
        enc = new VideoEncoder({
          output: (chunk) => {
            const b = new Uint8Array(chunk.byteLength); chunk.copyTo(b)
            owed += b.length * 8
            invoke('vc_frame', b, { headers: { 'x-ts': String(Math.max(0, Math.round(chunk.timestamp))), 'x-screen': screen ? '1' : '0' } }).catch(() => {})
          },
          error: (e) => { console.warn('encoder', e); enc = null },
        })
      }
      enc.configure({ codec: 'vp8', latencyMode: 'realtime', ...c })
      lastConf = performance.now(); wantKey = true
    },
    /** Follow the bandwidth estimate, but reconfigure (which costs a keyframe) at most every 5 s. */
    rate(bps, fps) {
      if (!enc || !conf) return
      const fpsChanged = fps && fps !== conf.framerate
      // Down within a second (the link is full now); up at most every 5 s.
      const down = bps < conf.bitrate * 0.8, up = bps > conf.bitrate * 1.2
      const wait = down ? 1000 : 5000
      if ((fpsChanged || down || up) && performance.now() - lastConf > wait) this.configure({ ...conf, bitrate: Math.round(bps), ...(fps ? { framerate: fps } : {}) })
    },
    get conf() { return conf },
    key() { wantKey = true },
    encode(source, ts) {
      if (!this.ready) return false
      const now = performance.now()
      owed = Math.max(0, owed - (conf?.bitrate ?? 0) * (now - drained) / 1000); drained = now
      if (conf && owed > conf.bitrate * 0.5) return false
      const f = new VideoFrame(source, { timestamp: ts })
      enc.encode(f, { keyFrame: wantKey }); wantKey = false
      f.close()
      return true
    },
    close() { try { enc?.close() } catch { /* closed */ } enc = null; conf = null },
  }
}

/** Linux: camera and shared screen → canvas → VP8 (WebCodecs) → app; app → VP8 decoders → canvases. */
function nativeMedia() {
  let stream = null, video = null, loop = null, t0 = 0, sink = null, pattern = 0, size = [640, 360], bwe = 1_500_000
  const canvas = new OffscreenCanvas(640, 360), cx = canvas.getContext('2d')
  const cam = encoder(false)
  // One camera and one screen decoder for each leg: in a two-person call they draw into the call
  // screen's canvases, in a group call into that person's tile.
  const inByLeg = new Map()
  const target = (leg, screen) => {
    if (vc.conf) { const t = surfaces.tiles[leg]; return t ? (screen ? t.share : t.cam) : null }
    return screen ? surfaces.share : surfaces.remote
  }
  function ins(leg) {
    let d = inByLeg.get(leg)
    if (!d) {
      d = { cam: drawer(false, () => target(leg, false), (late) => { if (late >= 0 && late < 5000) counts.delays.push(late) }, leg),
            share: drawer(true, () => target(leg, true), (late) => { if (late >= 0 && late < 5000) counts.shareDelays.push(late) }, leg) }
      d.cam.fresh(); d.share.fresh()
      inByLeg.set(leg, d)
    }
    return d
  }
  // Each leg has its own estimate; one encoder feeds them all, so it follows the slowest.
  const bweByLeg = new Map()
  // The share being sent: { track, video, canvas, cx, enc, loop, size, n, cfg, stream }
  let sh = null
  // Sound first; the share keeps its sharpness and gives up pictures per second (adapt.js).
  const budget = () => shareOut(bwe, { camLines: size[1], maxFps: vc.info?.maxFps ?? 30, dataSaver: !!vc.info?.dataSaver,
    share: sh ? { lines: sh.size[1] || sh.cfg.maxRes, fps: sh.cfg.fps } : null })
  let fb = fallback({ enabled: vc.info?.audioFallback ?? true }), lastCam = 0, lastShare = 0
  function configureCam() { const b = budget(); cam.configure({ width: size[0], height: size[1], bitrate: b.cam, framerate: b.camFps }) }
  /** What the call details panel shows of what we send. */
  const sending = { cam: { w: 0, h: 0, fps: 0, n: 0 }, screen: { w: 0, h: 0, fps: 0, n: 0 }, paused: false, at: performance.now() }
  function tally() {
    const now = performance.now(), secs = (now - sending.at) / 1000
    if (secs < 1) return
    for (const k of ['cam', 'screen']) { sending[k].fps = Math.round(sending[k].n / secs * 10) / 10; sending[k].n = 0 }
    sending.at = now
  }
  function draw(now) {
    const fake = vc.info?.fakeMedia
    if (fake) {
      // A moving test pattern: synthetic, never a camera.
      pattern++
      const [w, h] = size
      const bars = ['#c0c0c0', '#c0c000', '#00c0c0', '#00c000', '#c000c0', '#c00000', '#0000c0']
      bars.forEach((c, i) => { cx.fillStyle = c; cx.fillRect((i * w) / 7, 0, w / 7 + 1, h) })
      cx.fillStyle = '#fff'; cx.beginPath(); cx.arc(w / 2 + Math.sin(pattern / 20) * w / 3, h / 2, h / 8, 0, 7); cx.fill()
      cx.fillStyle = '#000'; cx.font = `${h / 12}px sans-serif`; cx.fillText(`Test pattern ${pattern}`, 20, h - 20)
      stampTime(cx, Date.now())
    } else if (video?.readyState >= 2) {
      cx.drawImage(video, 0, 0, size[0], size[1])
    } else return
    if (surfaces.self) {
      const s = surfaces.self, sc = s.getContext('2d')
      if (s.width !== size[0]) { s.width = size[0]; s.height = size[1] }
      sc.drawImage(canvas, 0, 0)
    }
    if (!stream && !fake) return
    if (sending.paused || !cam.conf) return
    // At the rate the budget allows (the loop runs at 30).
    if (now - lastCam < 1000 / (cam.conf.framerate ?? 30) - 4) return
    lastCam = now
    if (cam.encode(canvas, Math.round((now - t0) * 1000))) { counts.sent++; sending.cam.n++; sending.cam.w = size[0]; sending.cam.h = size[1] }
    tally()
  }
  function drawShare(now) {
    if (!sh) return
    const sfps = sh.enc.conf?.framerate ?? sh.cfg.fps
    if (sh.size[0] && now - lastShare < 1000 / sfps - 4) return
    lastShare = now
    const fake = vc.info?.fakeMedia
    const [sw, shh] = fake ? [1920, 1080] : [sh.video?.videoWidth ?? 0, sh.video?.videoHeight ?? 0]
    if (!sw || !shh) return
    const want = fitShare(sw, shh, sh.cfg.maxRes)
    if (want[0] !== sh.size[0] || want[1] !== sh.size[1]) {
      // A new size (another window, or a turned screen): new canvas size, new keyframe.
      sh.size = want; sh.canvas.width = want[0]; sh.canvas.height = want[1]
      const b = budget()
      sh.enc.configure({ width: want[0], height: want[1], bitrate: b.share, framerate: b.shareFps, contentHint: 'detail' })
    }
    sh.n++
    if (fake) {
      sh.cx.save(); sh.cx.scale(want[0] / sw, want[1] / shh); drawFakeScreen(sh.cx, sw, shh, sh.n); sh.cx.restore()
      if (want[0] >= 32 * BLOCK) stampTime(sh.cx, Date.now())
    } else {
      sh.cx.drawImage(sh.video, 0, 0, want[0], want[1])
    }
    if (sh.enc.encode(sh.canvas, Math.round((now - t0) * 1000))) { counts.shareSent++; sending.screen.n++; sending.screen.w = want[0]; sending.screen.h = want[1] }
    tally()
  }
  async function subscribe() {
    const { Channel } = await import('@tauri-apps/api/core')
    sink = new Channel()
    sink.onmessage = (buf) => {
      const b = new Uint8Array(buf)
      if (b.length < 14) return
      // flags (1 keyframe, 2 screen), the leg's number, RTP time (90 kHz), the frame
      const key = (b[0] & 1) === 1, screen = (b[0] & 2) === 2
      const dv = new DataView(b.buffer, b.byteOffset + 1, 12)
      const leg = dv.getUint32(0), ts = Number(dv.getBigUint64(4)) * 1000 / 90
      const d = ins(leg)
      ;(screen ? d.share : d.cam).take(key, ts, b.subarray(13))
    }
    await invoke('vc_subscribe', { channel: sink })
  }
  function fakeStream() {
    // Stands in for the system picker's answer in tests: a "screen" that is drawn, never captured.
    const track = { kind: 'video', onended: null, stop() {}, getSettings: () => ({ width: 1920, height: 1080 }) }
    return { getVideoTracks: () => [track], getTracks: () => [track] }
  }
  return {
    async prepare(c) {
      const lines = vc.info?.dataSaver ? 360 : (vc.info?.maxRes ?? 720)
      size = SIZES[lines] ?? SIZES[720]
      if (!vc.info?.fakeMedia) size = SIZES[Math.min(lines, 720)] // cameras rarely give more without a stall
      fb = fallback({ enabled: vc.info?.audioFallback ?? true }); sending.paused = false
      canvas.width = size[0]; canvas.height = size[1]
      t0 = performance.now()
      await subscribe()
      if (c.cam) await this.camera(true)
      loop = setInterval(() => draw(performance.now()), 33)
    },
    async camera(on) {
      if (!on) { stream?.getTracks().forEach((t) => t.stop()); stream = null; video = null; cam.close(); if (surfaces.self) surfaces.self.getContext('2d').clearRect(0, 0, 9999, 9999); return }
      if (!vc.info?.fakeMedia) {
        try {
          stream = await navigator.mediaDevices.getUserMedia({ audio: false, video: { deviceId: vc.devices.cam || vc.info?.camera || undefined, width: size[0], height: size[1], frameRate: 30 } })
          video = document.createElement('video'); video.muted = true; video.srcObject = stream; await video.play()
          listCameras()
        } catch (e) {
          say('The camera could not start: ' + (e?.message || e) + '. The call continues with sound only.')
          if (vc.call) vc.call.cam = false
          return
        }
      }
      configureCam()
    },
    mic(on) { invoke('vc_mute', { on: !on }).catch(() => {}) },
    connected() { cam.key() },
    receiving() { const out = {}; for (const [leg, d] of inByLeg) out[leg] = { cam: d.cam.info(), screen: d.share.info() }; return out },
    keyframe(screen) { if (screen) sh?.enc.key(); else cam.key() },
    bitrate(b, leg) {
      bweByLeg.set(leg ?? 0, b)
      bwe = Math.min(...bweByLeg.values())
      const x = budget(); cam.rate(x.cam, x.camFps); if (sh) sh.enc.rate(x.share, x.shareFps)
      // Too slow for pictures: the camera pauses and sound carries on; tried again later.
      const was = sending.paused
      sending.paused = fb.step(bwe, performance.now()) === 'pause'
      if (sending.paused !== was) {
        if (!sending.paused) cam.key()
        slowNote(sending.paused)
      }
    },
    sending() { tally(); return { ...sending, camTarget: cam.conf?.bitrate ?? null, camFpsTarget: cam.conf?.framerate ?? null, bwe } },
    legGone(leg) { const d = inByLeg.get(leg); if (d) { d.cam.close(); d.share.close(); inByLeg.delete(leg) } bweByLeg.delete(leg) },
    signal() {},
    async shareStart(cfg, send) {
      const fake = vc.info?.fakeMedia
      const pick = async () => {
        if (cancelNextPick) { cancelNextPick = false; throw Object.assign(new Error('cancelled'), { name: 'NotAllowedError' }) }
        if (fake) return fakeStream()
        await invoke('vc_share_asking')
        return navigator.mediaDevices.getDisplayMedia({
          video: { cursor: cfg.cursor ? 'always' : 'never', frameRate: { ideal: cfg.fps, max: cfg.fps }, displaySurface: 'window' },
          audio: false, selfBrowserSurface: 'exclude', preferCurrentTab: false,
        })
      }
      const begin = (track) => {
        const c2 = new OffscreenCanvas(2, 2)
        sh = { track, video: null, canvas: c2, cx: c2.getContext('2d'), enc: encoder(true), loop: null, size: [0, 0], n: 0, cfg }
        if (!fake) {
          try { track.contentHint = 'detail' } catch { /* not supported */ }
          const v = document.createElement('video'); v.muted = true; v.srcObject = new MediaStream([track]); v.play().catch(() => {})
          sh.video = v
          // Stopped from the system (GNOME's indicator): the share is over.
          track.onended = () => endShare()
        }
        sh.loop = setInterval(() => drawShare(performance.now()), Math.round(1000 / cfg.fps))
        cam.rate(budget().cam)
      }
      return startShare({ pick, begin, send })
    },
    shareStop() {
      if (!sh) return
      clearInterval(sh.loop); sh.enc.close()
      if (sh.video) sh.video.srcObject = null
      sh.track.onended = null
      sh = null
      cam.rate(budget().cam)
    },
    remoteShareGone(leg) { for (const [l, d] of inByLeg) if (leg == null || l === leg) d.share.clear() },
    stop() {
      clearInterval(loop); loop = null
      this.shareStop()
      this.camera(false)
      for (const d of inByLeg.values()) { d.cam.close(); d.share.close() }
      inByLeg.clear(); bweByLeg.clear()
      if (sink) sink.onmessage = () => {}
      sink = null
    },
  }
}

/** Windows and macOS: the webview's RTCPeerConnection, bound to the identities by the app. Compiles, not tested.
 *  Lines in order: sound, camera, screen (as on Linux and Android); the screen line sends once a share starts. */
function browserMedia() {
  let pc = null, local = null, room = '', screenTx = null, shareStream = null
  const gathered = () => new Promise((ok) => {
    if (pc.iceGatheringState === 'complete') return ok()
    pc.addEventListener('icegatheringstatechange', () => pc.iceGatheringState === 'complete' && ok())
    setTimeout(ok, 3000)
  })
  async function make(c) {
    room = c.room
    // STUN, TURN and relay-only from Settings (empty unless the user set them).
    const ice = await invoke('vc_ice').catch(() => null)
    pc = new RTCPeerConnection(iceServers(ice?.config, ice?.login))
    local = await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true }, video: c.cam ? { deviceId: vc.devices.cam || undefined } : false }).catch(() => navigator.mediaDevices.getUserMedia({ audio: true }))
    if (surfaces.selfVideo) surfaces.selfVideo.srcObject = local
    pc.ontrack = (ev) => {
      const vids = pc.getTransceivers().filter((t) => t.receiver.track.kind === 'video')
      const isScreen = vids.length > 1 && ev.transceiver === vids[1]
      const el = isScreen ? surfaces.shareVideo : surfaces.remoteVideo
      if (el) el.srcObject = new MediaStream([ev.track])
    }
    pc.onconnectionstatechange = () => {
      if (pc.connectionState === 'connected') {
        invoke('vc_media_up', { room }).then(() => videoEvent({ t: 'vcall.media', room, connectMs: null }))
        // Over what: the chosen pair's candidate types, as the Linux engine reports it.
        pc.getStats().then((st) => {
          const all = [...st.values()], pair = all.find((s) => s.type === 'candidate-pair' && s.nominated && s.state === 'succeeded')
          if (!pair) return
          const l = st.get(pair.localCandidateId), r = st.get(pair.remoteCandidateId)
          const p = pathOf(l?.candidateType, r?.candidateType, r?.address)
          videoEvent({ t: 'vcall.path', room, path: p, words: PATH_WORDS[p] })
        }).catch(() => {})
      }
      if (pc.connectionState === 'disconnected') videoEvent({ t: 'vcall.net', room, words: 'Reconnecting…' })
      if (pc.connectionState === 'failed') { say('The call could not connect.'); hangUp() }
    }
  }
  /** Puts our tracks on the lines, in order, all able to send and receive. */
  function attach() {
    const ts = pc.getTransceivers()
    const audio = ts.find((t) => t.receiver.track.kind === 'audio')
    const vids = ts.filter((t) => t.receiver.track.kind === 'video')
    for (const t of [audio, ...vids.slice(0, 2)]) if (t) t.direction = 'sendrecv'
    audio?.sender.replaceTrack(local.getAudioTracks()[0] ?? null)
    vids[0]?.sender.replaceTrack(local.getVideoTracks()[0] ?? null)
    screenTx = vids[1] ?? null
  }
  return {
    async prepare(c) { vc.call.browser = true },
    async camera(on) { local?.getVideoTracks().forEach((t) => (t.enabled = on)) },
    mic(on) { local?.getAudioTracks().forEach((t) => (t.enabled = on)) },
    connected() {}, keyframe() {}, bitrate() {},
    async signal(e) {
      if (e.t === 'vcall.offer') {
        await make(vc.call)
        await pc.setRemoteDescription({ type: 'offer', sdp: e.sdp })
        attach()
        await pc.setLocalDescription(await pc.createAnswer())
        await gathered()
        await invoke('vc_sdp', { room: e.room, sdp: pc.localDescription.sdp })
      } else if (e.t === 'vcall.answer') {
        await pc?.setRemoteDescription({ type: 'answer', sdp: e.sdp })
      }
    },
    async offer(c) {
      await make(c)
      for (const k of ['audio', 'video', 'video']) pc.addTransceiver(k, { direction: 'sendrecv' })
      attach()
      await pc.setLocalDescription(await pc.createOffer())
      await gathered()
      await invoke('vc_sdp', { room: c.room, sdp: pc.localDescription.sdp })
    },
    async shareStart(cfg, send) {
      const pick = () => navigator.mediaDevices.getDisplayMedia({ video: { cursor: cfg.cursor ? 'always' : 'never', frameRate: cfg.fps, displaySurface: 'window' }, audio: false, selfBrowserSurface: 'exclude', preferCurrentTab: false })
      const begin = (track) => {
        try { track.contentHint = 'detail' } catch { /* not supported */ }
        track.onended = () => endShare()
        screenTx?.sender.replaceTrack(track)
        const p = screenTx?.sender.getParameters()
        if (p?.encodings?.[0]) { p.encodings[0].maxFramerate = cfg.fps; p.degradationPreference = 'maintain-resolution'; screenTx.sender.setParameters(p).catch(() => {}) }
      }
      const r = await startShare({ pick, begin, send })
      if (r.ok) shareStream = r.stream
      return r
    },
    shareStop() { screenTx?.sender.replaceTrack(null); shareStream = null },
    remoteShareGone() { if (surfaces.shareVideo) surfaces.shareVideo.srcObject = null },
    stop() { pc?.close(); pc = null; local?.getTracks().forEach((t) => t.stop()); local = null; screenTx = null },
  }
}

const engines = {}
const media = {
  get e() { const k = vc.info?.engine === 'browser' ? 'browser' : 'native'; return (engines[k] ??= k === 'browser' ? browserMedia() : nativeMedia()) },
  prepare: (c) => media.e.prepare(c).catch((err) => console.warn('video', err)),
  camera: (on) => media.e.camera(on),
  mic: (on) => media.e.mic(on),
  connected: () => media.e.connected(),
  keyframe: (screen) => media.e.keyframe(screen),
  bitrate: (b, leg) => media.e.bitrate(b, leg),
  sending: () => media.e.sending?.() ?? null,
  receiving: () => media.e.receiving?.() ?? {},
  legGone: (leg) => media.e.legGone?.(leg),
  signal: (e) => media.e.signal(e),
  stop: () => { for (const k in engines) engines[k].stop() },
}

// ---------- self-test (debug builds with the test pattern only) ----------
/**
 * The soak test's caller (debug builds, test pattern only): keeps the call up for `minutes`,
 * shares the fictional screen for two minutes in the middle, and every 10 s notes what arrived.
 */
async function soak(minutes, start, wait, report) {
  const samples = []
  const end = performance.now() + minutes * 60_000
  const shareAt = performance.now() + Math.max(0, minutes / 2 - 1) * 60_000
  let shareState = 'before', path = vc.call?.path
  while (performance.now() < end) {
    counts.delays.length = 0
    const s0 = counts.shown, t = performance.now()
    await wait(10_000)
    if (shareState === 'before' && performance.now() >= shareAt) { await toggleShare(); shareState = 'on'; var shareFrom = counts.shareSent, shareStart = performance.now() }
    else if (shareState === 'on' && performance.now() - shareStart >= Math.min(120_000, minutes * 60_000 / 4)) {
      var shareSent = counts.shareSent - shareFrom, shareSecs = (performance.now() - shareStart) / 1000
      endShare(); shareState = 'done'
    }
    const st = vc.call?.stats
    path = vc.call?.path ?? path
    samples.push({ at: Math.round((t - (end - minutes * 60_000)) / 1000), phase: vc.call?.phase ?? 'none', fps: Math.round((counts.shown - s0) / ((performance.now() - t) / 1000) * 10) / 10,
      delay: summary(counts.delays), tone: st?.toneDelayMs ?? null, bwe: st?.bweKbps ?? null, rtt: st?.rttMs ?? null, sharing: shareState === 'on' })
    if (!vc.call) break
  }
  hangUp()
  report({ role: 'soak', minutes, ...start, path, samples, share: { sent: shareSent ?? 0, secs: shareSecs ?? 0 } })
}

export async function selftest() {
  const mode = vc.info?.selftest
  if (!mode) return
  const wait = (ms) => new Promise((r) => setTimeout(r, ms))
  const until = async (f, ms) => { const end = Date.now() + ms; while (Date.now() < end) { if (f()) return true; await wait(100) } return false }
  const report = (r) => invoke('vc_selftest_report', { report: r })
  if (mode === 'host-sfu') {
    // Hosts a group call with the first contact that pairs (a phone or an emulator), moves it to
    // the group-call server set in this copy's settings, and counts the pictures that arrive from
    // the other person's seat. Synthetic pictures and tone on this side.
    await pairOpen()
    setInterval(() => { if (vc.pair?.code && !vc.pair.code.sent) codeAnswer(true) }, 200)
    await until(() => vc.contacts.length > 0, 600_000)
    const other = vc.contacts[0]
    await startGroup()
    await until(() => vc.conf, 10_000)
    await inviteToGroup(other.fp)
    const joined = await until(() => (vc.conf?.members?.length ?? 0) >= 2, 120_000)
    await wait(3000)
    const t0 = performance.now()
    await useServer()
    const up = await until(() => vc.conf?.sfuUp, 60_000)
    const upMs = Math.round(performance.now() - t0)
    const seated = await until(() => vc.conf?.sfuUp && Object.keys(vc.conf?.seats ?? {}).includes(other.fp), 60_000)
    const seatedMs = Math.round(performance.now() - t0)
    await wait(4000)
    const s0 = counts.shown
    await wait(15_000)
    const fps = (counts.shown - s0) / 15
    const st = Object.values(vc.legs)[0]?.stats
    report({ role: 'host-sfu', links: Object.keys(vc.legs).length, joined, up, upMs, seated, seatedMs, receivedFps: fps, mode: vc.conf?.mode, seats: Object.keys(vc.conf?.seats ?? {}).length, streams: st?.streams, frameE2ee: st?.frameE2ee })
    await wait(1000)
    hangUp()
    return
  }
  if (mode === 'callee' || mode === 'callee-share') {
    await pairOpen()
    // Says yes to the code and answers the first call, as a person would.
    setInterval(() => { if (vc.pair?.code && !vc.pair.code.sent) codeAnswer(true); if (vc.incoming) acceptCall(false) }, 200)
    // Three seconds into the second share, keep one received picture of the fictional screen, so
    // the script can check its text is readable (OCR). Synthetic content only.
    let shot = null, secondAt = 0
    const shooter = setInterval(() => {
      if (shot || vc.call?.share?.remote !== 'on' || counts.shareSessions.length !== 1) return
      secondAt ||= performance.now()
      if (performance.now() - secondAt > 3000 && surfaces.share?.width > 2) shot = surfaces.share.toDataURL('image/png')
    }, 200)
    await until(() => vc.call?.phase === 'connected', 300_000)
    await until(() => vc.call?.path, 5000)
    const path = vc.call?.path
    let toneDelay = null
    let slowSeen = false
    const toner = setInterval(() => { if (vc.call?.stats?.toneDelayMs != null) toneDelay = vc.call.stats.toneDelayMs; if (vc.call?.remote?.slow) slowSeen = true }, 500)
    // callee-share: also shares the fictional screen for 20 seconds, for a phone to view.
    if (mode === 'callee-share') { await wait(5000); await toggleShare(); await wait(20_000); endShare() }
    await until(() => !vc.call, 600_000)
    clearInterval(shooter); clearInterval(toner)
    report({ role: 'callee', path, slowSeen, sent: counts.sent, shown: counts.shown, delays: summary(counts.delays), toneDelayMs: toneDelay, shareShot: shot,
      share: { states: counts.shareStates, sessions: counts.shareSessions.map((x) => ({ frames: x.frames, fps: Math.round(x.frames / x.secs * 10) / 10 })), delays: summary(counts.shareDelays), clearedAfterStop: counts.cleared ?? 0 } })
    return
  }
  // soak:MINUTES:ADDRESS holds the call that long (scripts/video-soak.sh); caller:ADDRESS is the
  // short loopback test.
  const soakMin = mode.startsWith('soak:') ? Number(mode.split(':')[1]) || 10 : 0
  let addr = soakMin ? mode.split(':').slice(2).join(':') : mode.slice('caller:'.length), found = 'address'
  await wait(2000)
  if (addr === 'nearby') {
    // Find the other copy the way a person would: Add contact > Nearby (mDNS on this network).
    found = 'nearby'; addr = ''
    const end = Date.now() + 30_000
    while (!addr && Date.now() < end) {
      const list = await invoke('vc_nearby').catch(() => [])
      addr = list.find((d) => d.name.startsWith('Test copy'))?.addr ?? ''
      if (!addr) await wait(500)
    }
    if (!addr) return report({ role: 'caller', error: 'no other copy was found nearby' })
  }
  const confirmer = setInterval(() => { if (vc.pair?.code && !vc.pair.code.sent) codeAnswer(true) }, 200)
  await pairWith('code', addr)
  clearInterval(confirmer)
  await until(() => vc.contacts.length > 0, 10_000)
  const c = vc.contacts[0]
  if (!c) return report({ role: 'caller', error: 'pairing failed: ' + (vc.pair?.error ?? '') })
  const t0 = performance.now()
  await startCall(c, 'video')
  const up = await until(() => vc.call?.phase === 'connected', 20_000)
  const how = { phase: vc.call?.phase ?? 'none', words: vc.call?.words ?? '', contact: c.name }
  const setup = Math.round(performance.now() - t0)
  const firstAt = performance.now()
  const pic = await until(() => counts.shown > 0, 10_000)
  const firstPicture = Math.round(performance.now() - t0)
  if (soakMin) return soak(soakMin, { setupMs: setup, firstPictureMs: Math.round(performance.now() - t0), connected: up, picture: pic }, wait, report)
    .catch((e) => report({ role: 'soak', error: 'the soak test stopped: ' + (e?.message ?? e) }))
  counts.delays.length = 0
  const s0 = counts.shown, e0 = counts.sent
  await wait(10_000)
  const fps = (counts.shown - s0) / 10, sentFps = (counts.sent - e0) / 10
  const st = vc.call?.stats, path = vc.call?.path
  const out = media.sending()
  // Screen sharing: a cancelled system picker first, then two shares with a stop between. The
  // callee measures what arrives.
  const before = counts.shareSent
  cancelNextPick = true
  await toggleShare()
  await wait(1000)
  const cancelled = { stateAfter: vc.call?.share.mine, framesSent: counts.shareSent - before }
  await toggleShare()
  const shareFrom = counts.shareSent
  await wait(8000)
  const shareSentFps = (counts.shareSent - shareFrom) / 8
  endShare()
  await wait(2000)
  await toggleShare()
  const again = vc.call?.share.mine
  await wait(4000)
  endShare()
  await wait(1500)
  hangUp()
  report({ role: 'caller', found, path, how, connected: up, picture: pic, setupMs: setup, toneDelayMs: st?.toneDelayMs, lossIn: st?.lossIn, bweKbps: st?.bweKbps, camSent: out, camKbps: (st?.streams ?? []).filter((x) => x.dir === 'out').map((x) => `${x.kind} ${x.kbps}`).join(', '), firstPictureMs: firstPicture, receivedFps: fps, sentFps, delays: summary(counts.delays), rttMs: st?.rttMs, audioJitterMs: st?.jitterMs, firstAt: Math.round(firstAt - t0),
    share: { cancelled, sentFps: shareSentFps, secondShare: again } })
}
function summary(d) {
  if (!d.length) return null
  const s = [...d].sort((a, b) => a - b), q = (p) => s[Math.min(s.length - 1, Math.floor(p * s.length))]
  return { n: s.length, median: q(0.5), p90: q(0.9), max: s[s.length - 1] }
}

/** For Call details: what we send, and what we receive on each leg (by leg number). */
export function mediaInfo() { return demoMedia ?? { out: media.sending(), inn: media.receiving() } }
// Demo mode: fictional calls and drawn pictures for screenshots (demo/video-demo.js).
let demoMedia = null
if (demo && typeof window !== 'undefined') import('./demo/video-demo.js').then((m) => m.install({ vc, surfaces, setDemoMedia: (x) => { demoMedia = x } }))
