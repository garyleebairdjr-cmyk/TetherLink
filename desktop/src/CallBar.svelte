<script>
  import { app, act } from './state.svelte.js'
  import { clock, formatPhone } from './lib.js'
  import Avatar from './Avatar.svelte'
  import Icon from './Icon.svelte'
  const c = $derived(app.status.call ?? {})
  const who = $derived(c.name || formatPhone(c.number) || 'Unknown number')
  const line = $derived(c.state === 'ringing' ? 'Incoming call' : c.ctl?.phase === 'dialing' ? 'Calling…' : c.ctl?.phase === 'held' ? 'On hold' : c.ctl?.since > 0 ? clock(app.now - c.ctl.since) : 'On your phone')
</script>
<div class="bar" class:ring={c.state === 'ringing'} role="alert">
  <Avatar name={c.name} number={c.number} size={36} card />
  <div class="who"><b>{who}</b><span>{line}</span></div>
  {#if c.state === 'ringing'}
    <button class="pill" onclick={() => act('mute')}>Silence</button>
    <button class="pill end" onclick={() => act('decline')}><Icon name="phone" size={18} /> Decline</button>
    <button class="pill go" onclick={() => act('answer')}><Icon name="phone" size={18} /> Answer on phone</button>
  {:else}
    {#if c.ctl}<button class="pill" class:on={c.ctl.muted} aria-pressed={!!c.ctl.muted} onclick={() => act(c.ctl.muted ? 'mic.on' : 'mic.off')}><Icon name={c.ctl.muted ? 'micoff' : 'mic'} size={18} /> {c.ctl.muted ? 'Unmute' : 'Mute'}</button>{/if}
    <button class="pill" class:on={c.speaker} aria-pressed={!!c.speaker} onclick={() => act(c.speaker ? 'speaker.off' : 'speaker.on')}><Icon name="speaker" size={18} /> Speaker</button>
    {#if app.view !== 'calls'}<button class="pill" onclick={() => (app.view = 'calls')}>More</button>{/if}
    <button class="pill end" onclick={() => act('decline')}>Hang up</button>
  {/if}
</div>
<style>
  .bar { display: flex; align-items: center; gap: 12px; padding: 10px 16px; background: var(--ink-panel); color: #fff; }
  .who { flex: 1; min-width: 0; display: flex; flex-direction: column; line-height: 1.3; } .who b { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; } .who span { font-size: 13px; opacity: .8; font-variant-numeric: tabular-nums; }
  .pill { border: 0; border-radius: 99px; padding: 8px 16px; background: #ffffff24; color: #fff; display: inline-flex; gap: 8px; align-items: center; white-space: nowrap; } .go { background: var(--go); } .pill.on { background: #fff; color: var(--ink-panel); } .end { background: var(--end); }
</style>
