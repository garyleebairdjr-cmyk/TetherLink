<script>
  // Live levels while this computer carries the call: the caller, this microphone, and whether it is lowered.
  import { invoke } from '@tauri-apps/api/core'
  let m = $state(null)
  $effect(() => {
    let live = true
    const tick = async () => { const r = await invoke('call_meter').catch(() => null); if (live) m = r }
    tick()
    const id = setInterval(tick, 200)
    return () => { live = false; clearInterval(id) }
  })
  const pct = (db) => Math.max(0, Math.min(100, ((db ?? -100) + 60) / 60 * 100))
</script>
{#if m?.processing}
  <div class="meter" aria-label="Call audio levels">
    <span>Caller</span><div class="bar"><i style:width="{pct(m.farDb)}%"></i></div>
    <span>Your mic</span><div class="bar" class:low={m.ducked}><i style:width="{pct(m.nearDb)}%"></i></div>
    <p class="state">{m.echo ? 'Echo heard, microphone muted' : m.ducked ? 'Microphone lowered while the caller talks' : 'Microphone open'}</p>
    <p class="lat" class:slow={m.farMs + m.nearMs > 150} title="Added by this computer, not counting Bluetooth or the phone network">
      Delay added here: {m.farMs} ms to your speaker, {m.nearMs} ms from your mic</p>
  </div>
{:else if m?.active}
  <p class="lat">Headphones or a plain connection: no echo processing.</p>
{/if}
<style>
  .meter { display: grid; grid-template-columns: auto 1fr; gap: 6px 10px; align-items: center; width: 100%; max-width: 300px; font-size: 12.5px; color: var(--dim); margin-top: 10px; }
  .bar { height: 8px; border-radius: 4px; background: var(--soft); overflow: hidden; } .bar i { display: block; height: 100%; background: var(--go); transition: width .15s; } .bar.low i { background: var(--warn); }
  .state, .lat { grid-column: 1 / -1; margin: 0; font-size: 12.5px; color: var(--dim); } .slow { color: var(--warn); }
</style>
