<script>
  // Records every microphone at once while the person stays quiet, then talks, and ranks them.
  import { app, call, saveConfig } from './state.svelte.js'
  let { busy = false } = $props()
  let rows = $state(null), running = $state(false), left = $state(0), playing = $state('')
  const SECS = 6
  const VERDICT = {
    good: ['Good', 'Clear voice, quiet room.'],
    quiet: ['Quiet', 'Works, but picks you up softly. Raise its volume, or let the call even out your voice.'],
    noisy: ['Noisy', 'Picks up a lot of background sound next to your voice.'],
    loud: ['Too loud', 'Your voice overloads it. Lower its volume.'],
    silent: ['Hears nothing', 'Muted, unplugged, or not the microphone you think.'],
  }
  async function run() {
    running = true; rows = null; left = SECS
    const tick = setInterval(() => (left = Math.max(0, left - 1)), 1000)
    const r = await call('test_mics')
    clearInterval(tick); running = false
    if (r) rows = r
  }
  async function play(name) { playing = name; await call('play_mic_test', { name }); playing = '' }
  const cur = $derived(app.settings?.config.call_mic ?? '')
</script>
<div class="mt">
  <div class="head"><div><b>Microphone test</b><small>Records every microphone at the same time for {SECS} seconds and ranks them. Recordings stay in memory for playback and are never saved.</small></div>
    <button disabled={running || busy} title={busy ? 'Not during a call' : ''} onclick={run}>{running ? 'Recording…' : rows ? 'Test again' : 'Test microphones'}</button></div>
  {#if running}
    <p class="say" aria-live="polite">{left > SECS - 1 ? 'Stay quiet for a moment…' : 'Now count from one to ten in your normal voice'} <span class="dim">({left} s)</span></p>
  {:else if rows}
    <ol class="rows">
      {#each rows as r, i (r.name)}
        <li class:best={i === 0 && r.score?.verdict === 'good'}>
          <div class="name"><b>{r.label || r.name}</b>{#if r.name === cur}<span class="tag">Used for calls</span>{/if}
            {#if r.error}<small class="warn">{r.error}</small>
            {:else}<small class={r.score.verdict === 'good' ? 'ok' : r.score.verdict === 'quiet' ? 'dim' : 'warn'}><b>{VERDICT[r.score.verdict][0]}.</b> {VERDICT[r.score.verdict][1]}</small>
              <small class="dim">Voice {r.score.voiceDb} dB · room {r.score.noiseDb} dB · clarity {r.score.clarityDb} dB{r.volume != null ? ` · volume ${r.volume}%` : ''}</small>{/if}</div>
          {#if !r.error}<span class="acts"><button disabled={!!playing} onclick={() => play(r.name)}>{playing === r.name ? 'Playing…' : 'Play'}</button>
            <button disabled={r.name === cur} onclick={() => saveConfig({ call_mic: r.name })}>Use for calls</button></span>{/if}
        </li>{/each}
    </ol>
    <p class="dim">Clarity is how far your voice stands above the room; higher is better. Play uses the call speaker.</p>
  {/if}
</div>
<style>
  .mt { display: grid; gap: 8px; padding: 6px 0; } .head { display: flex; gap: 16px; align-items: center; justify-content: space-between; } .head div { display: grid; } small { font-size: 13px; }
  .head small, .dim { color: var(--dim); } .warn { color: var(--warn); } .ok { color: var(--go-ink); } .say { margin: 0; font-weight: 500; }
  .rows { list-style: none; margin: 0; padding: 0; display: grid; gap: 6px; } .rows li { display: flex; gap: 12px; align-items: center; justify-content: space-between; padding: 8px 10px; border: 1px solid var(--line); border-radius: 10px; }
  .rows li.best { border-color: var(--go); } .name { display: grid; min-width: 0; } .acts { display: flex; gap: 6px; flex: none; }
  .tag { font-size: 11px; background: var(--accent-soft); border-radius: 6px; padding: 1px 6px; margin-left: 8px; }
</style>
