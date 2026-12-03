<script>
  // Call details: off until opened; the numbers of the call, refreshed every second. Nothing is
  // logged or stored. Relay addresses are only shown shortened.
  import { vc, mediaInfo, nameOf } from './video.svelte.js'
  import { details } from './details.js'
  let { close } = $props()
  let tick = $state(0)
  $effect(() => { const t = setInterval(() => tick++, 1000); return () => clearInterval(t) })
  const sections = $derived.by(() => {
    tick
    const m = mediaInfo()
    const c = vc.call
    if (!c) return []
    if (!vc.conf) {
      const first = Object.values(m.inn ?? {})[0]
      return [{ name: c.name, lines: details({ stats: c.stats, path: c.pathKind, out: m.out, inn: first }) }]
    }
    const viaServer = vc.conf.mode === 'sfu'
    return Object.values(vc.legs).map((l) => ({ name: nameOf(l.fp), lines: details({ stats: l.stats, path: l.pathKind, out: m.out, inn: m.inn?.[l.leg], viaServer }) }))
  })
</script>

<div class="details" role="dialog" aria-label="Call details">
  <div class="head"><h2>Call details</h2><button onclick={close} aria-label="Close call details">Close</button></div>
  {#each sections as s (s.name)}
    {#if sections.length > 1}<h3>{s.name}</h3>{/if}
    <dl>{#each s.lines as [k, v]}<dt>{k}</dt><dd>{v}</dd>{/each}</dl>
  {:else}<p>No connection yet.</p>{/each}
  <p class="dim">Measured by this computer, refreshed every second; nothing here is saved.</p>
</div>

<style>
  .details { position: absolute; right: 16px; top: 60px; z-index: 5; width: min(440px, calc(100vw - 32px)); max-height: calc(100vh - 180px); overflow: auto; background: #1b2030f2; color: #fff; border-radius: 14px; padding: 12px 16px; font-size: 14px; }
  .head { display: flex; justify-content: space-between; align-items: center; } h2 { font-size: 17px; margin: 0; } h3 { font-size: 15px; margin: 12px 0 4px; }
  .head button { background: #ffffff22; color: #fff; border: 0; border-radius: 8px; padding: 6px 12px; min-height: 36px; }
  dl { display: grid; grid-template-columns: max-content 1fr; gap: 4px 12px; margin: 6px 0; } dt { opacity: .75; } dd { margin: 0; }
  .dim { opacity: .65; font-size: 12px; }
</style>
