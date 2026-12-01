<script>
  import { app, call, pair, pairEnd, loadNet, confirm, btEnable, btCheck } from './state.svelte.js'
  import { osGuide } from './lib.js'
  import Firewall from './Firewall.svelte'
  import Icon from './Icon.svelte'
  $effect(() => { loadNet() })
  const step = $derived(app.pairStep ?? 'choose')
  const guide = $derived(osGuide(app.settings?.os))
  const st = $derived(app.btState)
  // Offer help by itself if nothing has happened for a while.
  let since = $state(0)
  $effect(() => { step; since = Date.now() })
  const slow = $derived(step === 'btcode' && app.now - since > 45000)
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
    <button class="way" disabled={!canWifi} onclick={() => pair('wifi')}><Icon name="wifi" size={28} /><span><b>Wi-Fi (recommended)</b><small>{!canWifi ? 'Turned off in Settings, Connection.' : app.net?.wifiName ? `Faster and simpler. Phone and computer both on ${app.net.wifiName}.` : 'Faster and simpler. Phone and computer on the same network.'}</small></span></button>
    <button class="way" disabled={!app.settings?.bluetoothSupported} onclick={() => pair('btready')}><Icon name="bt" size={28} /><span><b>Bluetooth</b><small>{!app.settings?.bluetoothSupported ? `Not available on ${guide.name} yet.` : 'No network, port or firewall change. Slower, and works within a few meters.'}</small></span></button>
    {#if app.status.peer}<div class="acts"><button onclick={pairEnd}>Cancel</button></div>{/if}
    <Firewall quiet />
  {:else if step === 'btready'}
    {@render steps(1)}<h1>Get both devices ready</h1>
    <ul class="checks">
      <li class:ok={st?.on}><i></i><span><b>This computer</b><small>{!st ? 'Checking…' : !st.adapter ? `No Bluetooth adapter was found. ${guide.bluetooth}` : st.on ? `Bluetooth is on. Your phone will see it as “${st.name}”.` : `Bluetooth is off. Continue will turn it on. ${guide.bluetooth}`}</small></span></li>
      <li><i></i><span><b>Your phone</b><small>Open Tether Link. Under <b>By Bluetooth</b>, tap <b>Open Bluetooth settings</b>, turn Bluetooth on, and <b>stay on that page</b>. Your phone can only be found while it is open.</small></span></li>
    </ul>
    <details><summary>Set this up before and it stopped working?</summary><p class="dim">Remove the old pairing on both sides first. On the phone’s Bluetooth page, tap the gear next to this computer and choose <b>Unpair</b> or <b>Forget</b>. Here, the next step offers <b>Forget</b>.</p></details>
    <div class="acts"><button class="primary" disabled={!st?.adapter} onclick={btEnable}>Continue</button><button onclick={btCheck}>Check again</button><button onclick={() => pair('choose')}>Back</button></div>
  {:else if step === 'bt'}
    {@render steps(2)}<h1>Choose your phone</h1>
    <p>Click it, then compare the 6-digit code and confirm on <b>both</b> devices. Wait for the next step to open by itself.</p>
    <div class="list" aria-live="polite">
      {#each bt.devices as d (d.addr)}<button class="way" disabled={!!bt.connecting} onclick={() => call('bt_pick', { addr: d.addr })}><Icon name="phone" size={24} /><span><b>{d.name}</b><small>{bt.connecting === d.name ? 'Pairing. Confirm on both devices…' : d.paired ? 'Paired by Bluetooth. Click to continue to the last step.' : 'Click to pair'}</small></span></button>{#if d.paired}<button class="link" onclick={() => forget(d)}>Not connecting? Forget {d.name} and pair again</button>{/if}
      {:else}<p class="dim">{bt.on ? 'Looking for phones…' : 'Search has stopped.'}</p>{/each}
    </div>
    {#if bt.asked}<p class="dim">Your connected phone was also asked to pair. Check it for a request.</p>{/if}
    {#if bt.on}<p class="dim">Phone not listed? Keep its Bluetooth page open and wait a few seconds, or choose this computer there.</p>{/if}
    {#if bt.error}<p class="warn">{bt.error}</p>{/if}
    <div class="acts">{#if !bt.on}<button class="primary" onclick={() => pair('bt')}>Search again</button>{/if}<button onclick={() => pair('choose')}>Back</button></div>
  {:else if app.pairing}
    {#if step === 'btcode'}{@render steps(3)}{/if}
    <h1>Now connect Tether Link</h1>
    <p>{#if step === 'btcode'}Bluetooth is paired. This last step proves to each app which device the other one is. {/if}Go back to <b>Tether Link on your phone</b> (not the camera app) and tap <b>Scan code</b>:</p>
    <img class="qr" src={app.pairing.qr} alt="Pairing code" />
    {#if step === 'wifi'}
      <p class="net"><Icon name="wifi" /> {#if app.net?.wifiName}This computer is on <b>{app.net.wifiName}</b>. Connect your phone to the same Wi-Fi.{:else}Your phone must be on the same network as this computer.{/if}</p>
      <p class="dim">{guide.wifi}</p>
      <p class="dim">No camera? On the phone, enter {app.pairing.addrs.join(' or ') || 'this computer’s address'} and compare a 6-digit code.</p>
    {:else}<p class="dim">No camera? On the phone, tap this computer’s name under <b>By Bluetooth</b> and compare a 6-digit code.</p>{/if}
    <p class="dim">The code works once, for two minutes.</p>
    {#if step === 'btcode'}<details open={slow}><summary>Phone cannot connect?</summary><ol class="dim">
      <li>Choose <b>New code</b> and scan again. Stay within a few meters.</li>
      <li>On the phone’s Bluetooth page, tap the gear next to this computer and turn on <b>Calls</b> and <b>Audio</b>, then scan again. Some phones seem to need this. Call and music sound may then move to this computer; turn both off again once it works if you do not want that.</li>
      <li>Still not? Go back, choose <b>Forget</b>, forget this computer on the phone too, and start over.</li></ol></details>{/if}
    <div class="acts"><button onclick={() => pair(step)}>New code</button><button onclick={() => pair('choose')}>Back</button></div>
  {:else if step === 'done'}
    <h1>{app.status.via ? 'Your phone is connected' : 'Almost done'}</h1>
    <ul class="checks">
      <li class:ok={app.status.peer}><i></i><span><b>Tether Link is paired</b><small>{app.status.peer ?? 'Waiting…'}</small></span></li>
      <li class:ok={app.status.via}><i></i><span><b>Connected</b><small>{app.status.via === 'bluetooth' ? 'By Bluetooth' : app.status.via ? 'By Wi-Fi' : 'Waiting for the phone. This can take up to two minutes.'}</small></span></li>
      <li class:ok={app.threads.length > 0}><i></i><span><b>Messages</b><small>{app.threads.length ? `${app.threads.length} chats synced` : app.status.via === 'bluetooth' ? 'Syncing. The first time can take a few minutes over Bluetooth.' : 'Syncing…'}</small></span></li>
    </ul>
    {#if !app.status.via}<p class="dim">On the phone, Tether Link’s top card says what it is waiting for.</p>{/if}
    <div class="acts"><button class="primary" onclick={() => { pairEnd(); app.view = 'chats' }}>{app.status.via ? 'Done' : 'Close'}</button></div>
  {:else}<p class="dim">One moment…</p>{/if}
</div></div>
{#snippet steps(n)}<ol class="steps" aria-label={`Step ${n} of 3`}>{#each ['Get ready', 'Pair Bluetooth', 'Connect Tether Link'] as t, i}<li class:on={i + 1 === n} class:past={i + 1 < n}>{t}</li>{/each}</ol>{/snippet}
<style>
  .wrap { flex: 1; overflow-y: auto; display: grid; place-items: center; padding: 24px; }
  .card { width: min(500px, 100%); background: var(--panel); border: 1px solid var(--line); border-radius: 16px; padding: 28px; display: grid; gap: 14px; }
  p { margin: 0; } .way { display: flex; gap: 16px; align-items: center; text-align: left; padding: 14px 16px; border-radius: 14px; width: 100%; color: var(--ink); } .way:hover:enabled { border-color: var(--accent); background: var(--accent-soft); } .way span { display: grid; } .way small { color: var(--dim); font-size: 13px; } .list { display: grid; gap: 8px; min-height: 48px; }
  .qr { width: 260px; height: 260px; background: #fff; padding: 8px; border-radius: 12px; justify-self: center; }
  .net { display: flex; gap: 10px; align-items: center; background: var(--soft); padding: 10px 12px; border-radius: 10px; } .warn { color: var(--warn); }
  .code { font-size: 44px; letter-spacing: 4px; font-variant-numeric: tabular-nums; }
  .acts { display: flex; gap: 8px; flex-wrap: wrap; }
  .steps { display: flex; gap: 8px; list-style: none; margin: 0; padding: 0; } .steps li { flex: 1; border-top: 3px solid var(--line); padding-top: 6px; font-size: 12.5px; color: var(--dim); } .steps .on { border-color: var(--accent); color: var(--ink); font-weight: 600; } .steps .past { border-color: var(--go); }
  .checks { list-style: none; margin: 0; padding: 0; display: grid; gap: 14px; } .checks li { display: flex; gap: 12px; } .checks i { flex: none; width: 20px; height: 20px; border-radius: 50%; border: 2px solid var(--track); margin-top: 1px; } .checks .ok i { background: var(--go); border-color: var(--go); position: relative; } .checks .ok i::after { content: ''; position: absolute; left: 5px; top: 2px; width: 4px; height: 8px; border: solid #fff; border-width: 0 2px 2px 0; transform: rotate(45deg); } .checks span { display: grid; gap: 2px; } .checks small { color: var(--dim); font-size: 13.5px; } details { color: var(--dim); } summary { cursor: pointer; font-size: 14px; } details ol { margin: 8px 0 0; padding-left: 20px; display: grid; gap: 6px; }
</style>
