<script>
  import { app, call, saveConfig, loadSettings, loadNet, pair, confirm, btStart, refresh, loadThreads, copy, say } from './state.svelte.js'
  import Toggle from './Toggle.svelte'
  import Firewall from './Firewall.svelte'
  let tab = $state('connection'), port = $state('')
  const c = $derived(app.settings?.config)
  const tabs = [['connection', 'Connection'], ['notifications', 'Notifications'], ['general', 'General'], ['keyboard', 'Keyboard'], ['about', 'About']]
  $effect(() => { loadSettings().then(() => (port = String(app.settings?.config.port ?? ''))); loadNet() })
  const set = (k) => (v) => saveConfig({ [k]: v })
  const valid = $derived(/^\d{4,5}$/.test(port) && +port >= 1024 && +port <= 65535)
  async function applyPort() { if (await saveConfig({ port: +port })) say(`Now using port ${port}`); setTimeout(loadNet, 400) }
  async function toggleLink(k, v) { await saveConfig({ [k]: v }); setTimeout(loadNet, 400) }
  async function forget() {
    if (await confirm('Unpair this phone and delete all its messages from this computer? They stay on the phone. Contact pictures kept only on this computer stay here.', 'Unpair and delete')) { await call('forget'); app.current = null; app.threads = []; refresh(); loadThreads() }
  }
  const diagnostics = $derived([`Tether Link ${app.settings?.version} (${app.settings?.os})`, `Connected: ${app.status.via ?? 'no'}`, `Wi-Fi: ${c?.wifi ? 'on' : 'off'}, port ${c?.port}, ${app.net?.listening ? 'listening' : 'not listening'}`, app.net?.error, `Bluetooth: ${c?.bluetooth ? 'on' : 'off'}`, `Firewall: ${app.net?.firewall ? app.net.firewall.product + ', ' + app.net.firewall.state : 'not checked'}`].filter(Boolean).join('\n'))
</script>
<div class="page"><h1>Settings</h1>
  <div class="seg" role="group">{#each tabs as [k, t]}<button class:on={tab === k} aria-pressed={tab === k} onclick={() => (tab = k)}>{t}</button>{/each}</div>
  {#if c}
    {#if tab === 'connection'}
      <div class="card"><h2>Phone</h2>
        <p>{#if app.status.peer}<b>{app.status.peer}</b>, {app.status.via ? (app.status.via === 'bluetooth' ? 'connected by Bluetooth' : 'connected by Wi-Fi') : 'not connected'}{:else}No phone is paired.{/if}</p>
        <div class="acts"><button onclick={pair}>{app.status.peer ? 'Pair a different phone' : 'Pair phone'}</button>{#if app.status.peer}<button class="danger" onclick={forget}>Unpair and delete messages</button>{/if}</div></div>
      <div class="card"><h2>Wi-Fi</h2>
        <Toggle label="Connect over Wi-Fi" note="Fastest. Uses one port on this computer." on={c.wifi} change={(v) => toggleLink('wifi', v)} />
        {#if c.wifi}
          <div class="row"><label for="port"><b>Port</b><small>Your phone follows a change on its own if it is connected now. Otherwise it looks for this computer again on the same Wi-Fi.</small></label>
            <span class="acts"><input id="port" bind:value={port} inputmode="numeric" maxlength="5" aria-invalid={!valid} /><button class="primary" disabled={!valid || +port === c.port} onclick={applyPort}>Apply</button></span></div>
          {#if !valid}<p class="warn">Enter a number between 1024 and 65535.</p>{/if}
          {#if app.net?.wifiName}<p class="dim">This computer is on {app.net.wifiName}.</p>{/if}
          {#if app.net?.addrs.length}<p class="dim">Address: {app.net.addrs.join(', ')}</p>{/if}
          <Firewall />
        {/if}</div>
      <div class="card"><h2>Bluetooth</h2>
        <Toggle label="Connect over Bluetooth" note={app.settings.bluetoothSupported ? 'Used when Wi-Fi is not available. Needs no port or firewall change.' : 'Not available on this system yet.'} on={c.bluetooth} disabled={!app.settings.bluetoothSupported} change={(v) => toggleLink('bluetooth', v)} />
        {#if c.bluetooth && app.settings.bluetoothSupported}
          {#if app.bt}<p>{app.bt.confirmed ? 'Finishing…' : app.bt.asked ? 'Your phone is being asked to pair. Accept on the phone (check its notifications), then compare the code here.' : 'Pairing mode is on for two minutes. On the phone, open Settings, Bluetooth and choose this computer.'}</p><div class="acts"><button onclick={() => call('bt_stop')}>Stop</button></div>
          {:else}<div class="acts"><button class="primary" onclick={btStart}>Pair by Bluetooth</button></div><p class="dim">{app.status.via ? 'Your phone will ask you to confirm.' : 'Makes this computer visible to nearby phones for two minutes.'}</p>{/if}
        {/if}</div>
    {:else if tab === 'notifications'}
      <div class="card"><h2>Show on this computer</h2>
        <Toggle label="Messages" on={c.notify_messages} change={set('notify_messages')} /><Toggle label="Incoming calls" on={c.notify_calls} change={set('notify_calls')} /><Toggle label="Other apps on the phone" on={c.notify_apps} change={set('notify_apps')} />
        <Toggle label="Hide message text" note="Show who it is from, but not what it says." on={c.hide_content} change={set('hide_content')} /></div>
    {:else if tab === 'general'}
      <div class="card"><h2>Appearance</h2><div class="seg" role="group">{#each [['system', 'Match system'], ['light', 'Light'], ['dark', 'Dark']] as [k, t]}<button class:on={c.theme === k} aria-pressed={c.theme === k} onclick={() => saveConfig({ theme: k })}>{t}</button>{/each}</div></div>
      <div class="card"><h2>Startup and window</h2>
        {#if app.settings.autostartSupported}<Toggle label="Start when I sign in" on={app.settings.autostart} change={async (v) => { await call('autostart_set', { on: v }); await loadSettings() }} />{/if}
        <Toggle label="Start hidden in the tray" on={c.start_hidden} change={set('start_hidden')} /><Toggle label="Keep running when the window is closed" note="Otherwise closing the window quits Tether Link." on={c.close_to_tray} change={set('close_to_tray')} /></div>
    {:else if tab === 'keyboard'}
      <div class="card"><h2>Keyboard shortcuts</h2><dl>{#each [['Ctrl+K', 'Search chats'], ['Ctrl+N', 'New SMS'], ['Ctrl+D', 'Calls'], ['Alt+↑ / Alt+↓', 'Previous or next chat'], ['Enter', 'Send, or call in the dialer'], ['Shift+Enter', 'New line'], ['Esc', 'Back to chats']] as [k, t]}<dt><kbd>{k}</kbd></dt><dd>{t}</dd>{/each}</dl></div>
    {:else}
      <div class="card"><h2>Tether Link {app.settings.version}</h2><p>Free software under GPL-3.0. No account, no cloud, no tracking.</p>
        <p class="dim">Your phone and computer talk directly to each other, encrypted. Messages are kept on this computer in a file only your user account can read; the file itself is not encrypted.</p>
        <h3>Diagnostics</h3><pre>{diagnostics}</pre><div class="acts"><button onclick={() => copy(diagnostics)}>Copy diagnostics</button></div></div>
    {/if}
  {/if}
</div>
<style>
  .card { background: var(--panel); border: 1px solid var(--line); border-radius: 14px; padding: 18px 20px; display: grid; gap: 8px; justify-items: stretch; } .card p { margin: 0; } .acts { display: flex; gap: 8px; flex-wrap: wrap; } .row { display: flex; justify-content: space-between; gap: 20px; align-items: center; padding: 4px 0 8px; } .row label { display: grid; } .row b { font-weight: 500; } .row small { color: var(--dim); font-size: 13px; } .row .acts { flex-wrap: nowrap; } #port { width: 92px; } .warn { color: var(--warn); } .seg { justify-self: start; }
  dl { display: grid; grid-template-columns: 150px 1fr; gap: 10px; margin: 0; align-items: center; } dd { margin: 0; } kbd { font: 12px monospace; background: var(--soft); border: 1px solid var(--line); border-radius: 6px; padding: 3px 7px; } pre { margin: 0; background: var(--soft); border-radius: 10px; padding: 12px; white-space: pre-wrap; font-size: 12.5px; }
</style>
