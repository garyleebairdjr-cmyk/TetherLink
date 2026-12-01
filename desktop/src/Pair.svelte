<script>
  import { app, call, pair, pairEnd, loadNet, confirm } from './state.svelte.js'
  import Firewall from './Firewall.svelte'
  import Icon from './Icon.svelte'
  $effect(() => { loadNet() })
  const step = $derived(app.pairStep ?? 'choose')
  const canBt = $derived(app.settings?.bluetoothSupported && app.settings?.config.bluetooth)
  const canWifi = $derived(app.settings?.config.wifi)
  const bt = $derived(app.bt ?? { devices: [] })
  async function forget(d) {
    if (await confirm(`Forget the Bluetooth pairing with ${d.name} on this computer? Also forget this computer on the phone, then pair again.`, 'Forget')) { await call('bt_forget', { addr: d.addr }); pair('bt') }
  }
</script>
<div class="wrap"><div class="card">
  {#if app.code}
    <h1>Does {app.code.name} show this code?</h1>
    <p class="code">{app.code.code.slice(0, 3)} {app.code.code.slice(3)}</p>
    <div class="acts"><button class="primary" onclick={() => call('pair_answer', { yes: true })}>They match</button>
      <button onclick={() => call('pair_answer', { yes: false })}>No, cancel</button></div>
  {:else if step === 'choose'}
    <h1>Connect your phone</h1>
    <p class="dim">Install Tether Link on your Android phone and open it, then choose how to connect. You only do this once, and you can use both later.</p>
    <button class="way" disabled={!canWifi} onclick={() => pair('wifi')}><Icon name="wifi" size={28} /><span><b>Wi-Fi</b><small>{!canWifi ? 'Turned off in Settings, Connection.' : app.net?.wifiName ? `Faster. Phone and computer both on ${app.net.wifiName}.` : 'Faster. Phone and computer on the same network.'}</small></span></button>
    <button class="way" disabled={!canBt} onclick={() => pair('bt')}><Icon name="bt" size={28} /><span><b>Bluetooth</b><small>{!app.settings?.bluetoothSupported ? 'Not available on this system yet.' : !canBt ? 'Turned off in Settings, Connection.' : 'No network, port or firewall change. Slower, and works within a few meters.'}</small></span></button>
    {#if app.status.peer}<div class="acts"><button onclick={pairEnd}>Cancel</button></div>{/if}
    <Firewall quiet />
  {:else if step === 'bt'}
    <p class="dim">Step 1 of 2</p><h1>Choose your phone</h1>
    <p>On the phone, open <b>Settings → Connections → Bluetooth</b> and keep that page open so this computer can find it.</p>
    <div class="list" aria-live="polite">
      {#each bt.devices as d (d.addr)}<button class="way" disabled={!!bt.connecting} onclick={() => call('bt_pick', { addr: d.addr })}><Icon name="phone" size={24} /><span><b>{d.name}</b><small>{bt.connecting === d.name ? 'Pairing. Confirm on both devices…' : d.paired ? 'Already paired by Bluetooth. Click to continue.' : 'Click to pair'}</small></span></button>{#if d.paired}<button class="link" onclick={() => forget(d)}>Not connecting? Forget {d.name} and pair again</button>{/if}
      {:else}<p class="dim">{bt.on ? 'Looking for phones…' : 'Search has stopped.'}</p>{/each}
    </div>
    {#if bt.asked}<p class="dim">Your connected phone was also asked to pair. Check it for a request.</p>{/if}
    {#if bt.on}<p class="dim">Phone not listed? This computer is visible now, so you can also choose it on the phone’s Bluetooth page.</p>{/if}
    {#if bt.error}<p class="warn">{bt.error}</p>{/if}
    <div class="acts">{#if !bt.on}<button class="primary" onclick={() => pair('bt')}>Search again</button>{/if}<button onclick={() => pair('choose')}>Back</button></div>
  {:else if app.pairing}
    {#if step === 'btcode'}<p class="dim">Step 2 of 2. Bluetooth is paired.</p>{/if}
    <h1>Now connect Tether Link</h1>
    <p>In <b>Tether Link on your phone</b> (not the camera app), tap <b>Scan code</b>:</p>
    <img class="qr" src={app.pairing.qr} alt="Pairing code" />
    {#if step === 'wifi'}
      <p class="net"><Icon name="wifi" /> {#if app.net?.wifiName}This computer is on <b>{app.net.wifiName}</b>. Connect your phone to the same Wi-Fi.{:else}Your phone must be on the same network as this computer.{/if}</p>
      <p class="dim">No camera? On the phone, enter {app.pairing.addrs.join(' or ') || 'this computer’s address'} and compare a 6-digit code.</p>
    {:else}<p class="dim">No camera? On the phone, tap this computer’s name under <b>By Bluetooth</b> and compare a 6-digit code.</p>{/if}
    <p class="dim">The code works once, for two minutes.{#if step === 'btcode'} If the phone says it could not pair, go back and choose Forget.{/if}</p>
    <div class="acts"><button onclick={() => pair(step)}>New code</button><button onclick={() => pair('choose')}>Back</button></div>
  {:else}<p class="dim">One moment…</p>{/if}
</div></div>
<style>
  .wrap { flex: 1; overflow-y: auto; display: grid; place-items: center; padding: 24px; }
  .card { width: min(500px, 100%); background: var(--panel); border: 1px solid var(--line); border-radius: 16px; padding: 28px; display: grid; gap: 14px; }
  p { margin: 0; } .way { display: flex; gap: 16px; align-items: center; text-align: left; padding: 14px 16px; border-radius: 14px; width: 100%; color: var(--ink); } .way:hover:enabled { border-color: var(--accent); background: var(--accent-soft); } .way span { display: grid; } .way small { color: var(--dim); font-size: 13px; } .list { display: grid; gap: 8px; min-height: 48px; }
  .qr { width: 260px; height: 260px; background: #fff; padding: 8px; border-radius: 12px; justify-self: center; }
  .net { display: flex; gap: 10px; align-items: center; background: var(--soft); padding: 10px 12px; border-radius: 10px; } .warn { color: var(--warn); }
  .code { font-size: 44px; letter-spacing: 4px; font-variant-numeric: tabular-nums; }
  .acts { display: flex; gap: 8px; flex-wrap: wrap; }
</style>
