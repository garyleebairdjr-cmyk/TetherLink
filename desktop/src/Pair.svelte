<script>
  import { app, call, pair, loadNet, copy } from './state.svelte.js'
  import Firewall from './Firewall.svelte'
  import Icon from './Icon.svelte'
  $effect(() => { loadNet() })
</script>
<div class="wrap"><div class="card">
  {#if app.code}
    <h1>Does {app.code.name} show this code?</h1>
    <p class="code">{app.code.code.slice(0, 3)} {app.code.code.slice(3)}</p>
    <div class="acts"><button class="primary" onclick={() => call('pair_answer', { yes: true })}>They match</button>
      <button onclick={() => call('pair_answer', { yes: false })}>No, cancel</button></div>
  {:else if app.pairing}
    <h1>Scan with Tether Link on your phone</h1>
    <img class="qr" src={app.pairing.qr} alt="Pairing code" />
    <p class="net"><Icon name="wifi" /> {#if app.net?.wifiName}This computer is on <b>{app.net.wifiName}</b>. Connect your phone to the same Wi-Fi.{:else}Your phone must be on the same network as this computer.{/if}{#if app.pairing.bluetooth} Without Wi-Fi, scanning the code pairs by Bluetooth.{/if}</p>
    <p class="dim">The code works once, for two minutes. No camera? On the phone, enter {app.pairing.addrs.join(' or ') || 'this computer’s address'}.</p>
    <div class="acts"><button onclick={pair}>New code</button><button onclick={() => { app.pairing = null; call('pair_close') }}>Cancel</button></div>
  {:else}
    <h1>Connect your phone</h1>
    <ol><li>Install Tether Link on your Android phone and open it.</li>
      <li>{#if app.net?.wifiName}Connect the phone to <b>{app.net.wifiName}</b>, the Wi-Fi this computer is on.{:else}Connect the phone to the same network as this computer.{/if}</li>
      <li>Show the code here and scan it inside the Tether Link phone app.</li></ol>
    <div class="acts"><button class="primary big" onclick={pair}>Show pairing code</button></div>
  {/if}
  {#if !app.code}<Firewall quiet />{/if}
</div></div>
<style>
  .wrap { flex: 1; overflow-y: auto; display: grid; place-items: center; padding: 24px; }
  .card { width: min(480px, 100%); background: var(--panel); border: 1px solid var(--line); border-radius: 16px; padding: 28px; display: grid; gap: 14px; }
  ol { margin: 0; padding-left: 22px; display: grid; gap: 8px; } p { margin: 0; }
  .qr { width: 260px; height: 260px; background: #fff; padding: 8px; border-radius: 12px; justify-self: center; }
  .net { display: flex; gap: 10px; align-items: center; background: var(--soft); padding: 10px 12px; border-radius: 10px; }
  .code { font-size: 44px; letter-spacing: 4px; font-variant-numeric: tabular-nums; }
  .acts { display: flex; gap: 8px; flex-wrap: wrap; }
</style>
