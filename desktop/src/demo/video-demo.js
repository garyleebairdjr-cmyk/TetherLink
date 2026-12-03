// Video calls in demo mode, for screenshots: fictional contacts and calls from demo/fixture.json,
// and pictures drawn here (animated test patterns of a person, a fictional computer screen and a
// fictional phone screen). Nothing uses a camera, a microphone, the network or a real screen.
import fixture from '../../../demo/fixture.json'
import { scenes } from './demo.js'

const V = fixture.video
const nameOf = (fp) => V.contacts.find((c) => c.fp === fp)?.name ?? (fp === V.group.waiting.fp ? V.group.waiting.name : 'Contact')
const HUES = { 'demo-fp-jordan': 200, 'demo-fp-sam': 140, 'demo-fp-taylor': 30, me: 280 }

/** What each picture surface shows: 'person:FP', 'desktop' or 'phone'. */
let paint = {}
let timer = null

export function install({ vc, surfaces, setDemoMedia }) {
  const now = () => Date.now()
  const room = 'demo-room'
  function call(extra = {}) {
    const fp = V.call.with
    return { room, fp, name: nameOf(fp), kind: 'video', outgoing: false, phase: 'connected', words: 'Connected', since: now() - V.call.secs * 1000,
      mic: true, cam: true, audioOnly: false, remote: { cam: true, mic: true }, path: 'Connected over your Wi-Fi', pathKind: 'lan', hold: false,
      stats: { ...V.call.stats, relay: undefined }, connectMs: 640, share: { mine: 'off', remote: 'none', note: '', noteAt: 0, viewing: true }, ...extra }
  }
  function media({ myShare = false, theirShare = false } = {}) {
    setDemoMedia({ out: { cam: V.call.mine, screen: myShare ? V.call.myShare : null },
      inn: { 1: { cam: V.call.theirs, screen: theirShare ? V.call.theirShare : null } } })
  }
  function reset() {
    vc.incoming = null; vc.call = null; vc.conf = null; vc.legs = {}; vc.speaking = ''; vc.hands = {}; vc.chat = []; vc.unread = 0
    paint = {}; setDemoMedia(null)
  }
  function oneToOne(extra, m, p) {
    reset()
    vc.call = call(extra)
    media(m)
    paint = { remote: 'person:' + V.call.with, self: 'person:me', ...p }
    run()
  }
  function group({ waiting = false, share = false } = {}) {
    reset()
    const members = [{ fp: 'me', name: fixture.computer.name, me: true, host: true },
      ...V.group.members.map((fp) => ({ fp, name: nameOf(fp), guest: fp === V.group.guest }))]
    vc.call = { ...call(), room: '', fp: '', name: 'Group call', group: true }
    vc.conf = { conf: 'demo', host: 'me', isHost: true, me: 'me', members, legs: Object.fromEntries(V.group.members.map((fp, i) => [fp, 'demo-leg-' + i])),
      waiting: waiting ? [V.group.waiting] : [], locked: false, waitingRoom: true, mode: 'mesh', invites: [], sfuSet: false, warnAt: 4 }
    vc.legs = Object.fromEntries(V.group.members.map((fp, i) => ['demo-leg-' + i, { leg: i + 1, fp, connected: true, remote: { cam: true, mic: fp !== V.group.muted },
      share: share && i === 1 ? 'on' : 'none', viewing: true, note: '', noteAt: 0, stats: V.call.stats, path: 'Connected over your Wi-Fi', pathKind: 'lan', gain: 1 }]))
    vc.speaking = V.group.speaking
    setDemoMedia({ out: { cam: { w: 960, h: 540, fps: 24 }, screen: null },
      inn: Object.fromEntries(V.group.members.map((_, i) => [i + 1, { cam: { w: 960, h: 540, fps: 24 }, screen: null }])) })
    paint = { self: 'person:me', tiles: true }
    run()
  }
  Object.assign(scenes, {
    'video-idle': () => { reset(); stop() },
    'video-incoming': () => { reset(); vc.incoming = { room, fp: V.call.with, name: nameOf(V.call.with), kind: 'video', conf: null } },
    'video-call': () => oneToOne({}, {}, {}),
    // Call details over a relay: the relay's address is shown only in part.
    'video-call-relay': () => oneToOne({ path: 'Connected through a relay', pathKind: 'relay', stats: V.call.stats }, {}, {}),
    'video-their-share': () => oneToOne({ share: { mine: 'off', remote: 'on', note: '', noteAt: 0, viewing: true } }, { theirShare: true }, { share: 'phone' }),
    'video-sharing': () => oneToOne({ share: { mine: 'on', remote: 'none', note: '', noteAt: 0, viewing: true } }, { myShare: true }, {}),
    'video-group': () => group(),
    'video-waiting': () => group({ waiting: true }),
    'video-group-share': () => group({ share: true }),
  })

  function run() {
    if (timer) return
    const t0 = performance.now()
    timer = setInterval(() => {
      const t = (performance.now() - t0) / 1000
      if (paint.remote) draw(surfaces.remote, paint.remote, t, 1280, 720)
      if (paint.self) draw(surfaces.self, paint.self, t, 640, 360)
      if (paint.share) draw(surfaces.share, paint.share, t, 720, 1600)
      if (paint.tiles) for (const [leg, s] of Object.entries(surfaces.tiles ?? {})) {
        const l = Object.values(vc.legs).find((x) => String(x.leg) === leg)
        if (l) { draw(s.cam, 'person:' + l.fp, t, 960, 540); if (l.share === 'on') draw(s.share, 'desktop', t, 1920, 1080) }
      }
    }, 1000 / 15)
  }
  function stop() { clearInterval(timer); timer = null }
}

function draw(canvas, what, t, w, h) {
  if (!canvas) return
  if (canvas.width !== w || canvas.height !== h) { canvas.width = w; canvas.height = h }
  const g = canvas.getContext('2d')
  if (what === 'phone') return phone(g, w, h, t)
  if (what === 'desktop') return desktop(g, w, h, t)
  person(g, w, h, t, what.slice('person:'.length))
}

/** A drawn person: a coloured room, a figure that sways a little, and a moving test bar. */
function person(g, w, h, t, fp) {
  const hue = HUES[fp] ?? 260
  const bg = g.createLinearGradient(0, 0, 0, h)
  bg.addColorStop(0, `hsl(${hue} 45% 78%)`); bg.addColorStop(1, `hsl(${hue} 35% 52%)`)
  g.fillStyle = bg; g.fillRect(0, 0, w, h)
  // A shelf and a window behind.
  g.fillStyle = `hsl(${hue} 30% 88% / .7)`; g.fillRect(w * 0.06, h * 0.12, w * 0.22, h * 0.3)
  g.fillStyle = `hsl(${(hue + 40) % 360} 30% 40% / .5)`; g.fillRect(w * 0.7, h * 0.3, w * 0.24, h * 0.03)
  const x = w / 2 + Math.sin(t * 0.9) * w * 0.02, y = h * 0.62 + Math.sin(t * 1.7) * h * 0.008
  const r = h * 0.17
  g.fillStyle = `hsl(${(hue + 180) % 360} 40% 35%)`
  g.beginPath(); g.ellipse(x, y + r * 2.3, r * 2.1, r * 1.5, 0, Math.PI, 0); g.fill()
  g.fillStyle = 'hsl(28 45% 70%)'
  g.beginPath(); g.arc(x, y - r * 0.2, r, 0, Math.PI * 2); g.fill()
  g.fillStyle = 'hsl(25 30% 25%)'
  g.beginPath(); g.arc(x - r * 0.35, y - r * 0.3, r * 0.09, 0, Math.PI * 2); g.arc(x + r * 0.35, y - r * 0.3, r * 0.09, 0, Math.PI * 2); g.fill()
  g.strokeStyle = 'hsl(25 30% 25%)'; g.lineWidth = r * 0.06
  g.beginPath(); g.arc(x, y - r * 0.05, r * 0.4, 0.2 * Math.PI, 0.8 * Math.PI); g.stroke()
  // A test bar, so a still picture is easy to tell from a moving one.
  g.fillStyle = '#fff8'; g.fillRect(((t * 0.25) % 1) * w, h - 6, w * 0.08, 6)
}

/** A fictional phone screen: a list of chats in a made-up messaging app. */
function phone(g, w, h, t) {
  g.fillStyle = '#f4f6fb'; g.fillRect(0, 0, w, h)
  g.fillStyle = '#3557c5'; g.fillRect(0, 0, w, 150)
  g.fillStyle = '#fff'; g.font = '600 44px sans-serif'; g.fillText('Garden club', 40, 100)
  const rows = [['Plant swap Saturday', 'Bring cuttings, labels on'], ['Tomato seedlings', 'Ready to pot up this week'], ['Watering rota', 'Week 3: beds 1 to 4'],
    ['Compost delivery', 'Arrives Thursday morning'], ['Shed key', 'Back on the hook'], ['Seed order', 'Beans, peas, sunflowers']]
  rows.forEach(([a, b], i) => {
    const y = 200 + i * 190
    g.fillStyle = '#fff'; g.fillRect(24, y, w - 48, 160)
    g.fillStyle = `hsl(${i * 55} 55% 60%)`; g.beginPath(); g.arc(100, y + 80, 46, 0, Math.PI * 2); g.fill()
    g.fillStyle = '#1b2030'; g.font = '600 36px sans-serif'; g.fillText(a, 170, y + 68)
    g.fillStyle = '#5a6275'; g.font = '30px sans-serif'; g.fillText(b, 170, y + 116)
  })
  // A finger-like dot moving down the list.
  g.fillStyle = '#3557c588'; g.beginPath(); g.arc(w * 0.7, 300 + ((t * 120) % 1000), 34, 0, Math.PI * 2); g.fill()
}

/** A fictional computer screen: a text document beside a small chart. */
function desktop(g, w, h, t) {
  g.fillStyle = '#dfe4ee'; g.fillRect(0, 0, w, h)
  g.fillStyle = '#fff'; g.fillRect(w * 0.05, h * 0.06, w * 0.55, h * 0.88)
  g.fillStyle = '#26324d'; g.fillRect(w * 0.05, h * 0.06, w * 0.55, 56)
  g.fillStyle = '#fff'; g.font = '600 28px sans-serif'; g.fillText('Garden plan.txt', w * 0.07, h * 0.06 + 38)
  g.fillStyle = '#1b2030'; g.font = '30px sans-serif'
  const lines = ['Bed 1: tomatoes, basil', 'Bed 2: beans, peas', 'Bed 3: squash', 'Bed 4: herbs', '', 'Water: mornings, twice a week', 'Compost: turn on Sundays']
  lines.forEach((l, i) => g.fillText(l, w * 0.08, h * 0.06 + 120 + i * 52))
  g.fillStyle = '#fff'; g.fillRect(w * 0.64, h * 0.06, w * 0.31, h * 0.5)
  ;[0.5, 0.8, 0.35, 0.65].forEach((v, i) => { g.fillStyle = `hsl(${150 + i * 30} 50% 50%)`; const bh = v * h * 0.36; g.fillRect(w * 0.67 + i * w * 0.07, h * 0.5 - bh, w * 0.05, bh) })
  g.fillStyle = '#26324d'; g.beginPath(); g.moveTo(w * 0.3 + Math.sin(t) * 40, h * 0.7); g.lineTo(w * 0.3 + Math.sin(t) * 40 + 18, h * 0.7 + 42); g.lineTo(w * 0.3 + Math.sin(t) * 40, h * 0.7 + 34); g.fill()
}
