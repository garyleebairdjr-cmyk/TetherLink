// How much of the connection each picture may use, and when to stop sending pictures. The
// network side (str0m's congestion control) gives the estimate; these rules share it out.
// Sound always comes first: it is taken off the estimate before any picture gets a share.

/** What sound needs, bits per second (Opus at about 32 kbit/s, with packet overhead). */
export const AUDIO_BPS = 64_000
/** Below this much for pictures, the camera stops (sound continues), if the setting allows. */
export const PAUSE_BELOW = 120_000
/** Pictures start again once this much is there for a few seconds, or on a retry. */
export const RESUME_AT = 300_000
/** Share of a shared screen's best rate at which it gets its full pictures per second. */
export const SHARE_FULL = 0.4

/** Best camera rate for a picture height, when the connection allows. */
export function camMax(lines, dataSaver) {
  if (dataSaver) return 300_000
  return lines >= 1080 ? 2_500_000 : lines >= 720 ? 1_500_000 : lines >= 540 ? 900_000 : 600_000
}
/** Best rate for a shared screen of this height at its full frame rate. */
export function shareMax(lines, dataSaver) {
  if (dataSaver) return 500_000
  return lines >= 1440 ? 4_000_000 : lines >= 1080 ? 2_500_000 : 1_500_000
}

/**
 * Shares out the estimate `bwe` (bits per second).
 * o: { camLines, maxFps, dataSaver, share: null | { lines, fps } }
 * Returns { cam, camFps, share, shareFps } in bits per second and pictures per second.
 * A shared screen keeps its resolution and gives up pictures per second first, so text stays
 * readable on a slow connection.
 */
export function budget(bwe, o) {
  const video = Math.max(0, bwe - AUDIO_BPS)
  const fpsCap = o.dataSaver ? Math.min(15, o.maxFps ?? 30) : (o.maxFps ?? 30)
  const cmax = camMax(o.camLines ?? 720, o.dataSaver)
  if (!o.share) {
    const cam = clamp(video * 0.85, 100_000, cmax)
    return { cam, camFps: cam < 250_000 ? Math.min(15, fpsCap) : fpsCap, share: 0, shareFps: 0 }
  }
  const smax = shareMax(o.share.lines, o.dataSaver)
  const cam = clamp(video * 0.25, 100_000, o.dataSaver ? 150_000 : 600_000)
  const share = clamp(video * 0.65, 150_000, smax)
  const want = o.dataSaver ? Math.min(5, o.share.fps) : o.share.fps
  // Fewer pictures, each as sharp as at the full rate. A mostly still screen of text looks
  // right at the full rate from about 40% of the best rate (1 Mbit/s at 1080p); below that, the
  // pictures per second fall with the rate.
  const shareFps = Math.max(2, Math.min(want, Math.round(want * share / (smax * SHARE_FULL))))
  return { cam, camFps: Math.min(15, fpsCap), share, shareFps }
}

function clamp(x, lo, hi) { return Math.max(lo, Math.min(hi, x)) }

/**
 * When to stop and restart pictures. `step(bwe, now)` returns 'send' or 'pause'.
 * Paused after 4 s below PAUSE_BELOW for pictures; sending again after 4 s at RESUME_AT or more,
 * and tried again every 20 s (a paused sender has little traffic for the estimate to grow on).
 */
export function fallback({ enabled = true, holdMs = 4000, retryMs = 20_000 } = {}) {
  let state = 'send', since = null, pausedAt = 0
  return {
    get state() { return state },
    step(bwe, now) {
      if (!enabled) return state
      const video = bwe - AUDIO_BPS
      if (state === 'send') {
        if (video < PAUSE_BELOW) { since ??= now; if (now - since >= holdMs) { state = 'pause'; since = null; pausedAt = now } } else since = null
      } else {
        if (video >= RESUME_AT) { since ??= now; if (now - since >= holdMs) { state = 'send'; since = null } } else since = null
        if (state === 'pause' && now - pausedAt >= retryMs) { state = 'send'; since = null }
      }
      return state
    },
  }
}
