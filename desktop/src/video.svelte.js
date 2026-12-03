// Video calls with other Tether Link installs: contacts, pairing, and the call itself.
// On Linux the network side runs in the app (str0m) and sound never enters the webview: here we
// only capture the camera, encode it with WebCodecs (VP8), and draw what the other side sends.
// On Windows and macOS the webview's own WebRTC does everything ("browser" engine; compiles, not tested).
import { invoke, demo } from './backend.js'
import { say, confirm } from './state.svelte.js'

export const vc = $state({
  info: null, contacts: [], log: [], loaded: false,
  /** The current call: { room, fp, name, kind, outgoing, phase, words, since, mic, cam, audioOnly, remote, path, hold, connectMs } */
  call: null,
  /** A call ringing here: { room, fp, name, kind } */
  incoming: null,
  /** Pairing in progress: { qr, link, addrs, code, name, busy, nearby, error } */
  pair: null,
  devices: { cams: [], cam: '' },
})

const run = (c, a, opt) => invoke(c, a, opt)
const tryRun = (c, a) => run(c, a).catch((e) => { say(String(e)); return undefined })

export async function loadVideo() {
  if (demo) { vc.info = { engine: 'none', short: '', addrs: [] }; vc.loaded = true; return }
  vc.info = (await tryRun('vc_info')) ?? vc.info
  vc.contacts = (await tryRun('vc_contacts')) ?? []
  vc.log = (await tryRun('vc_calls')) ?? []
  vc.loaded = true
}

// ---------- pairing ----------
export async function pairOpen() {
  const r = await tryRun('vc_pair_open')
  if (r) vc.pair = { ...r, code: null, name: '', busy: '', nearby: null, error: '' }
}
export function pairClose() { vc.pair = null; run('vc_pair_close').catch(() => {}) }
export async function pairWith(how, value) {
  if (!vc.pair) vc.pair = { code: null, name: '', busy: '', nearby: null, error: '' }
  vc.pair.busy = how; vc.pair.error = ''
  try {
    const name = await run(how === 'link' ? 'vc_pair_link' : 'vc_pair_code', how === 'link' ? { text: value } : { addr: value })
    say(`${name} is now a contact.`); pairClose(); loadVideo()
  } catch (e) {
    if (vc.pair) { vc.pair.busy = ''; vc.pair.code = null; vc.pair.error = String(e) }
  }
}
export async function findNearby() {
  if (!vc.pair) return
  vc.pair.nearby = 'looking'
  const r = await tryRun('vc_nearby')
  if (vc.pair) vc.pair.nearby = r ?? []
}
export function codeAnswer(yes) {
  run('vc_pair_answer', { yes })
  if (vc.pair) vc.pair.code = yes ? { ...vc.pair.code, sent: true } : null
}
export async function rename(fp, name) { await tryRun('vc_rename', { fp, name }); loadVideo() }
export async function setVerified(fp, yes) { await tryRun('vc_verify', { fp, yes }); loadVideo() }
export async function removeContact(c) {
  if (await confirm(`Remove ${c.name}? You can no longer call each other until you pair again.`, 'Remove')) { await tryRun('vc_remove', { fp: c.fp }); loadVideo() }
}

// ---------- calls ----------
const PHASE_WORDS = { connecting: 'Connecting…', ringing: 'Ringing…', answering: 'Connecting…', connected: 'Connected', reconnecting: 'Reconnecting…' }
export async function startCall(c, kind = 'video') {
  if (vc.call) return say('You are already in a call.')
  vc.call = newCall({ room: '', fp: c.fp, name: c.name, kind, outgoing: true, phase: 'connecting' })
  const room = await run('vc_call', { fp: c.fp, kind }).catch((e) => { vc.call = null; say(String(e)); return null })
  if (room && vc.call) { vc.call.room = room; media.prepare(vc.call) }
}
function newCall(x) {
  const cam = x.kind === 'video' && (vc.info?.startCamera ?? true)
  return { words: PHASE_WORDS[x.phase], since: 0, mic: true, cam, audioOnly: x.kind !== 'video', remote: { cam: x.kind === 'video', mic: true }, path: '', hold: false, stats: null, ...x }
}
export async function acceptCall(audioOnly = false) {
  const i = vc.incoming
  if (!i) return
  stopRing(); vc.incoming = null
  vc.call = newCall({ ...i, outgoing: false, phase: 'answering', kind: audioOnly ? 'audio' : i.kind })
  if (audioOnly) vc.call.cam = false
  media.prepare(vc.call)
  await run('vc_accept', { room: i.room, audioOnly }).catch((e) => { say(String(e)); endLocal() })
}
export function declineCall() {
  const i = vc.incoming
  stopRing(); vc.incoming = null
  if (i) run('vc_decline', { room: i.room }).catch(() => {})
}
export function hangUp() {
  const c = vc.call
  if (c?.room) run('vc_hangup', { room: c.room }).catch(() => {})
  endLocal()
}
function endLocal() { media.stop(); vc.call = null }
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
  if (c?.room) run('vc_extra', { room: c.room, body: { t: 'video.state', camera: c.cam, mic: c.mic } }).catch(() => {})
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
  if (!t.startsWith('vcall') && !t.startsWith('vpair') && t !== 'vcontacts') return
  const mine = (x) => vc.call && (!vc.call.room || vc.call.room === x.room)
  switch (t) {
    case 'vcontacts': loadVideo(); break
    case 'vpair.code': if (vc.pair) vc.pair.code = { code: e.code, name: e.name }; else vc.pair = { code: { code: e.code, name: e.name }, busy: 'code', error: '' }; break
    case 'vpair.done': say(`${e.name} is now a contact.`); if (vc.pair && !vc.pair.busy) pairClose(); loadVideo(); break
    case 'vpair.ended': if (vc.pair?.code) { vc.pair.code = null; vc.pair.error = 'Pairing did not finish. The codes must match and both people must confirm.' } break
    case 'vcall.progress': if (mine(e)) { vc.call.room = e.room; vc.call.phase = e.state; vc.call.words = PHASE_WORDS[e.state] } break
    case 'vcall.incoming':
      if (vc.call || vc.incoming) break // the app answers "busy" itself only when it knows; one at a time here
      vc.incoming = { room: e.room, fp: e.fp, name: e.name, kind: e.kind }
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
    case 'vcall.path': if (mine(e)) vc.call.path = e.words; break
    case 'vcall.net': if (mine(e)) { vc.call.words = e.words; vc.call.phase = e.words.startsWith('Reconnecting') ? 'reconnecting' : vc.call.phase } break
    case 'vcall.stats': if (mine(e)) { vc.call.stats = e; if (vc.call.phase === 'reconnecting' && e.rttMs != null) { vc.call.phase = 'connected'; vc.call.words = 'Connected' } } break
    case 'vcall.keyframe': media.keyframe(); break
    case 'vcall.bitrate': media.bitrate(e.bps); break
    case 'vcall.state': if (mine(e)) vc.call.remote = { cam: e.camera !== false, mic: e.mic !== false }; break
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
// Elements the call screen gives us: where to draw the other side and our own picture.
export const surfaces = { remote: null, self: null }
/** Counters for the self-test and the Devices panel. */
export const counts = { sent: 0, shown: 0, delays: [] }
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

/** Linux: camera → canvas → VP8 (WebCodecs) → app; app → VP8 decoder → canvas. */
function nativeMedia() {
  let stream = null, video = null, enc = null, dec = null, loop = null, wantKey = true, bps = 800_000, lastConf = 0, t0 = 0, sink = null, haveKey = false, pattern = 0, size = [640, 360]
  const canvas = new OffscreenCanvas(640, 360), cx = canvas.getContext('2d')
  function configure() {
    enc?.configure({ codec: 'vp8', width: size[0], height: size[1], bitrate: bps, framerate: 30, latencyMode: 'realtime' })
    lastConf = performance.now(); wantKey = true
  }
  function startEncoder() {
    if (enc) return
    enc = new VideoEncoder({
      output: (chunk) => {
        const b = new Uint8Array(chunk.byteLength); chunk.copyTo(b)
        run('vc_frame', b, { headers: { 'x-ts': String(Math.max(0, Math.round(chunk.timestamp))) } }).catch(() => {})
      },
      error: (e) => { console.warn('encoder', e); enc = null },
    })
    configure()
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
    if (!enc || enc.encodeQueueSize > 2) return
    const ts = Math.round((now - t0) * 1000)
    const f = new VideoFrame(canvas, { timestamp: ts })
    enc.encode(f, { keyFrame: wantKey }); wantKey = false; counts.sent++
    f.close()
  }
  function decoderFor() {
    dec?.close?.()
    haveKey = false
    dec = new VideoDecoder({
      output: (frame) => {
        const r = surfaces.remote
        if (r) {
          if (r.width !== frame.displayWidth) { r.width = frame.displayWidth; r.height = frame.displayHeight }
          const rc = r.getContext('2d', { willReadFrequently: !!vc.info?.selftest })
          rc.drawImage(frame, 0, 0)
          if (vc.info?.selftest && frame.displayWidth >= 32 * BLOCK) {
            const late = (Date.now() % 2 ** 32) - readTime(rc)
            if (late >= 0 && late < 5000) counts.delays.push(late)
          }
        }
        counts.shown++
        frame.close()
      },
      error: () => { run('vc_keyframe').catch(() => {}); setTimeout(decoderFor) },
    })
    dec.configure({ codec: 'vp8', optimizeForLatency: true })
  }
  async function subscribe() {
    const { Channel } = await import('@tauri-apps/api/core')
    sink = new Channel()
    sink.onmessage = (buf) => {
      const b = new Uint8Array(buf)
      if (b.length < 10 || !dec || dec.state !== 'configured') return
      const key = b[0] === 1
      if (!haveKey && !key) return
      haveKey = true
      const ts = Number(new DataView(b.buffer, b.byteOffset + 1, 8).getBigUint64(0)) * 1000 / 90
      try { dec.decode(new EncodedVideoChunk({ type: key ? 'key' : 'delta', timestamp: ts, data: b.subarray(9) })) } catch { run('vc_keyframe').catch(() => {}); decoderFor() }
    }
    await run('vc_subscribe', { channel: sink })
  }
  return {
    async prepare(c) {
      size = SIZES[vc.info?.maxRes] ?? SIZES[720]
      if (!vc.info?.fakeMedia) size = SIZES[Math.min(vc.info?.maxRes ?? 720, 720)] // cameras rarely give more without a stall
      canvas.width = size[0]; canvas.height = size[1]
      t0 = performance.now()
      decoderFor()
      await subscribe()
      if (c.cam) await this.camera(true)
      loop = setInterval(() => draw(performance.now()), 33)
    },
    async camera(on) {
      if (!on) { stream?.getTracks().forEach((t) => t.stop()); stream = null; video = null; enc?.close?.(); enc = null; if (surfaces.self) surfaces.self.getContext('2d').clearRect(0, 0, 9999, 9999); return }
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
      startEncoder()
    },
    mic(on) { run('vc_mute', { on: !on }).catch(() => {}) },
    connected() { wantKey = true },
    keyframe() { wantKey = true },
    bitrate(b) {
      // Follow the estimate, but reconfigure (which costs a keyframe) at most every 5 seconds.
      const want = Math.max(150_000, Math.min(b * 0.85, size[1] >= 720 ? 2_500_000 : 1_200_000))
      if (Math.abs(want - bps) / bps > 0.2 && performance.now() - lastConf > 5000) { bps = Math.round(want); configure() }
    },
    signal() {},
    stop() {
      clearInterval(loop); loop = null
      this.camera(false)
      try { dec?.close() } catch { /* closed */ }
      dec = null
      if (sink) sink.onmessage = () => {}
      sink = null
    },
  }
}

/** Windows and macOS: the webview's RTCPeerConnection, bound to the identities by the app. Compiles, not tested. */
function browserMedia() {
  let pc = null, local = null, room = ''
  const gathered = () => new Promise((ok) => {
    if (pc.iceGatheringState === 'complete') return ok()
    pc.addEventListener('icegatheringstatechange', () => pc.iceGatheringState === 'complete' && ok())
    setTimeout(ok, 3000)
  })
  async function make(c) {
    room = c.room
    pc = new RTCPeerConnection({ iceServers: [] })
    local = await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true }, video: c.cam ? { deviceId: vc.devices.cam || undefined } : false }).catch(() => navigator.mediaDevices.getUserMedia({ audio: true }))
    local.getTracks().forEach((t) => pc.addTrack(t, local))
    if (!local.getVideoTracks().length) pc.addTransceiver('video', { direction: 'recvonly' })
    if (surfaces.selfVideo) surfaces.selfVideo.srcObject = local
    pc.ontrack = (ev) => { if (surfaces.remoteVideo) surfaces.remoteVideo.srcObject = ev.streams[0] ?? new MediaStream([ev.track]) }
    pc.onconnectionstatechange = () => {
      if (pc.connectionState === 'connected') run('vc_media_up', { room }).then(() => videoEvent({ t: 'vcall.media', room, connectMs: null }))
      if (pc.connectionState === 'disconnected') videoEvent({ t: 'vcall.net', room, words: 'Reconnecting…' })
      if (pc.connectionState === 'failed') { say('The call could not connect.'); hangUp() }
    }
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
        await pc.setLocalDescription(await pc.createAnswer())
        await gathered()
        await run('vc_sdp', { room: e.room, sdp: pc.localDescription.sdp })
      } else if (e.t === 'vcall.answer') {
        await pc?.setRemoteDescription({ type: 'answer', sdp: e.sdp })
      }
    },
    async offer(c) {
      await make(c)
      await pc.setLocalDescription(await pc.createOffer())
      await gathered()
      await run('vc_sdp', { room: c.room, sdp: pc.localDescription.sdp })
    },
    stop() { pc?.close(); pc = null; local?.getTracks().forEach((t) => t.stop()); local = null },
  }
}

const engines = {}
const media = {
  get e() { const k = vc.info?.engine === 'browser' ? 'browser' : 'native'; return (engines[k] ??= k === 'browser' ? browserMedia() : nativeMedia()) },
  prepare: (c) => media.e.prepare(c).catch((err) => console.warn('video', err)),
  camera: (on) => media.e.camera(on),
  mic: (on) => media.e.mic(on),
  connected: () => media.e.connected(),
  keyframe: () => media.e.keyframe(),
  bitrate: (b) => media.e.bitrate(b),
  signal: (e) => media.e.signal(e),
  stop: () => { for (const k in engines) engines[k].stop() },
}

// ---------- self-test (debug builds with the test pattern only) ----------
export async function selftest() {
  const mode = vc.info?.selftest
  if (!mode) return
  const wait = (ms) => new Promise((r) => setTimeout(r, ms))
  const until = async (f, ms) => { const end = Date.now() + ms; while (Date.now() < end) { if (f()) return true; await wait(100) } return false }
  const report = (r) => invoke('vc_selftest_report', { report: r })
  if (mode === 'callee') {
    await pairOpen()
    // Says yes to the code and answers the first call, as a person would.
    setInterval(() => { if (vc.pair?.code && !vc.pair.code.sent) codeAnswer(true); if (vc.incoming) acceptCall(false) }, 200)
    await until(() => vc.call?.phase === 'connected', 120_000)
    await until(() => !vc.call, 120_000)
    report({ role: 'callee', sent: counts.sent, shown: counts.shown, delays: summary(counts.delays) })
    return
  }
  const addr = mode.slice('caller:'.length)
  await wait(2000)
  const confirmer = setInterval(() => { if (vc.pair?.code && !vc.pair.code.sent) codeAnswer(true) }, 200)
  await pairWith('code', addr)
  clearInterval(confirmer)
  await until(() => vc.contacts.length > 0, 10_000)
  const c = vc.contacts[0]
  if (!c) return report({ role: 'caller', error: 'pairing failed: ' + (vc.pair?.error ?? '') })
  const t0 = performance.now()
  await startCall(c, 'video')
  const up = await until(() => vc.call?.phase === 'connected', 20_000)
  const setup = Math.round(performance.now() - t0)
  const firstAt = performance.now()
  const pic = await until(() => counts.shown > 0, 10_000)
  const firstPicture = Math.round(performance.now() - t0)
  counts.delays.length = 0
  const s0 = counts.shown, e0 = counts.sent
  await wait(10_000)
  const fps = (counts.shown - s0) / 10, sentFps = (counts.sent - e0) / 10
  const st = vc.call?.stats
  hangUp()
  report({ role: 'caller', connected: up, picture: pic, setupMs: setup, firstPictureMs: firstPicture, receivedFps: fps, sentFps, delays: summary(counts.delays), rttMs: st?.rttMs, audioJitterMs: st?.jitterMs, firstAt: Math.round(firstAt - t0) })
}
function summary(d) {
  if (!d.length) return null
  const s = [...d].sort((a, b) => a - b), q = (p) => s[Math.min(s.length - 1, Math.floor(p * s.length))]
  return { n: s.length, median: q(0.5), p90: q(0.9), max: s[s.length - 1] }
}
