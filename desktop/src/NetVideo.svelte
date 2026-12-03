<script>
  // Settings > Connection > Video calls and the internet. Everything starts empty: no server is used
  // until the user puts one here. Each server learns something; the words below say what.
  import { app, saveConfig, confirm } from './state.svelte.js'
  import { invoke } from './backend.js'
  import Toggle from './Toggle.svelte'
  import { PUBLIC_STUN, splitServers } from './netvideo.js'
  const c = $derived(app.settings?.config)
  let stun = $state('')
  let turn = $state('')
  let turnUser = $state('')
  let turnPass = $state('')
  let hasPass = $state(false)
  let signal = $state('')
  let sfu = $state('')
  let sfuSecret = $state('')
  let hasSfuSecret = $state(false)
  let lo = $state('')
  let hi = $state('')
  let sig = $state({ state: 'off' })
  let result = $state({})
  let busy = $state('')
  $effect(() => {
    if (!c) return
    stun = (c.stun_servers ?? []).join('\n'); turn = c.turn_server ?? ''; signal = c.signal_server ?? ''; sfu = c.sfu_server ?? ''
    lo = String(c.ice_port_min ?? 47200); hi = String(c.ice_port_max ?? 47299)
  })
  async function refresh() {
    const s = await invoke('vc_net_state').catch(() => null)
    if (!s) return
    sig = s.signal; hasPass = s.turnPass; hasSfuSecret = s.sfuSecret
    if (!turnUser) turnUser = s.turnUser
  }
  $effect(() => { refresh(); const id = setInterval(refresh, 2000); return () => clearInterval(id) })
  async function save(change, what) {
    result = { ...result, [what]: (await saveConfig(change)) ? { ok: true, text: 'Saved.' } : { ok: false, text: 'Not saved.' } }
  }
  async function test(what) {
    busy = what
    try { result = { ...result, [what]: { ok: true, text: await invoke('vc_net_test', { what }) } } }
    catch (e) { result = { ...result, [what]: { ok: false, text: String(e) } } }
    busy = ''
  }
  async function saveTurn() {
    try {
      await invoke('vc_turn_login', { user: turnUser.trim(), pass: turnPass ? turnPass : null })
      turnPass = ''
      await save({ turn_server: turn.trim(), relay_only: turn.trim() ? c.relay_only : false }, 'turn')
      refresh()
    } catch (e) { result = { ...result, turn: { ok: false, text: String(e) } } }
  }
  async function saveSfu() {
    try {
      if (sfuSecret.trim() || !sfu.trim()) await invoke('vc_sfu_secret', { secret: sfu.trim() ? sfuSecret : '' })
      sfuSecret = ''
      await save({ sfu_server: sfu.trim() }, 'sfu')
      refresh()
    } catch (e) { result = { ...result, sfu: { ok: false, text: String(e) } } }
  }
  async function usePublic() {
    const list = PUBLIC_STUN.map((s) => `${s.host} (run by ${s.by})`).join(', ')
    const ok = await confirm(`Use public STUN servers? ${list}. A STUN server learns this computer's public IP address and the time each call starts, and its operator may keep that. It never sees or hears the call.`, 'Use them')
    if (ok) { stun = PUBLIC_STUN.map((s) => s.host).join('\n'); await save({ stun_servers: PUBLIC_STUN.map((s) => s.host) }, 'stun') }
  }
  const portsOk = $derived(/^\d{4,5}$/.test(lo) && /^\d{4,5}$/.test(hi) && +lo >= 1024 && +hi <= 65535 && +hi >= +lo && +hi - +lo <= 1000)
  const sigWords = $derived(sig.state === 'connected' ? 'Connected to the signaling server.' : sig.state === 'connecting' ? 'Connecting to the signaling server…' : sig.state === 'error' ? sig.words : '')
</script>
{#if c}
<div class="card"><h2>Video calls and the internet</h2>
  <p class="dim">On the same network, calls need nothing here: devices find each other and connect directly. To call across the internet, add a STUN server, and for strict networks a TURN relay; a signaling server lets two devices find each other when neither can reach the other directly. You can run all three yourself (docs/VIDEO_SELFHOST.md). None is set unless you set it.</p>
  <Toggle label="Local network only" note="No STUN, TURN or signaling server is used, and contacts are only called at local addresses." on={c.lan_only ?? false} change={(v) => saveConfig({ lan_only: v, relay_only: v ? false : c.relay_only })} />
  {#if !c.lan_only}
    <h3>STUN servers</h3>
    <p class="dim">One per line, host or host:port. A STUN server learns this computer's public IP address and when calls start; it never sees or hears a call.</p>
    <textarea rows="3" bind:value={stun} placeholder="stun.example.com:3478" aria-label="STUN servers"></textarea>
    <div class="acts"><button class="primary" onclick={() => save({ stun_servers: splitServers(stun) }, 'stun')}>Save</button><button disabled={busy === 'stun' || !(c.stun_servers ?? []).length} onclick={() => test('stun')}>{busy === 'stun' ? 'Testing…' : 'Test'}</button><button onclick={usePublic}>Use public STUN servers…</button></div>
    {#if result.stun}<p class:ok={result.stun.ok} class:warn={!result.stun.ok} role="status">{result.stun.text}</p>{/if}

    <h3>TURN relay</h3>
    <p class="dim">Carries the call when no direct path works. The relay sees both IP addresses, when and how much you talk, but cannot decrypt the call. UDP only. The user name and password are kept in a file only your account can read, never in settings backups.</p>
    <div class="grid">
      <label>Server<input bind:value={turn} placeholder="turn.example.com:3478" autocomplete="off" /></label>
      <label>User name<input bind:value={turnUser} autocomplete="off" /></label>
      <label>Password<input type="password" bind:value={turnPass} placeholder={hasPass ? 'saved; type to change' : ''} autocomplete="new-password" /></label>
    </div>
    <div class="acts"><button class="primary" onclick={saveTurn}>Save</button><button disabled={busy === 'turn' || !c.turn_server} onclick={() => test('turn')}>{busy === 'turn' ? 'Testing…' : 'Test'}</button></div>
    {#if result.turn}<p class:ok={result.turn.ok} class:warn={!result.turn.ok} role="status">{result.turn.text}</p>{/if}
    {#if c.turn_server}<Toggle label="Calls only through the relay" note="The other side then never learns this computer's address. Calls may be slower." on={c.relay_only ?? false} change={(v) => saveConfig({ relay_only: v })} />{/if}

    <h3>Signaling server</h3>
    <p class="dim">Paste the address your server printed when it started: HOST:PORT/FINGERPRINT. It passes call setup between your devices; it cannot read or change it, and it learns which devices are online, which device calls which, and when.</p>
    <input bind:value={signal} placeholder="signal.example.com:47300/…" autocomplete="off" aria-label="Signaling server" />
    <div class="acts"><button class="primary" onclick={() => save({ signal_server: signal.trim() }, 'signal')}>Save</button><button disabled={busy === 'signal' || !c.signal_server} onclick={() => test('signal')}>{busy === 'signal' ? 'Testing…' : 'Test'}</button></div>
    {#if result.signal}<p class:ok={result.signal.ok} class:warn={!result.signal.ok} role="status">{result.signal.text}</p>{/if}
    {#if c.signal_server && sigWords}<p class="dim" role="status">{sigWords}</p>{/if}

    <h3>Group-call server (optional)</h3>
    <p class="dim">Only needed for group calls of more than 4 people; without it, everyone in a call connects to everyone. Run it yourself with <code>tetherlink-signal --sfu</code> (docs/VIDEO_SELFHOST.md) and paste the address it prints and the secret from its secret file. When you host a call through it, this computer makes each person a join token that lasts 10 minutes. Every picture and sound is encrypted end to end before it reaches the server, with the call's own key: the server cannot see or hear the call. It does learn everyone's IP address, which keys are in which call, when, and how much each person sends. Phones cannot join calls through the server yet.</p>
    <div class="grid two">
      <label>Server<input bind:value={sfu} placeholder="sfu.example.com:47300/…" autocomplete="off" /></label>
      <label>Secret<input type="password" bind:value={sfuSecret} placeholder={hasSfuSecret ? 'saved; type to change' : ''} autocomplete="new-password" /></label>
    </div>
    <div class="acts"><button class="primary" onclick={saveSfu}>Save</button><button disabled={busy === 'sfu' || !c.sfu_server || !hasSfuSecret} onclick={() => test('sfu')}>{busy === 'sfu' ? 'Testing…' : 'Test'}</button></div>
    {#if result.sfu}<p class:ok={result.sfu.ok} class:warn={!result.sfu.ok} role="status">{result.sfu.text}</p>{/if}
  {/if}
  <h3>Call ports</h3>
  <div class="row"><span class="lbl"><b>UDP ports for calls</b><small>Each call uses one. Open this range in a firewall to be reachable.</small></span>
    <span class="acts"><input class="port" bind:value={lo} inputmode="numeric" maxlength="5" aria-label="First port" />to<input class="port" bind:value={hi} inputmode="numeric" maxlength="5" aria-label="Last port" /><button disabled={!portsOk || (+lo === c.ice_port_min && +hi === c.ice_port_max)} onclick={() => save({ ice_port_min: +lo, ice_port_max: +hi }, 'ports')}>Apply</button></span></div>
  {#if !portsOk}<p class="warn">Ports from 1024 to 65535, at most 1000 wide.</p>{/if}
</div>
{/if}
<style>
  .card { background: var(--panel); border: 1px solid var(--line); border-radius: 14px; padding: 18px 20px; display: grid; gap: 8px; } .card p { margin: 0; }
  .acts { display: flex; gap: 8px; flex-wrap: wrap; align-items: center; } textarea { width: 100%; resize: vertical; font: inherit; }
  .grid { display: grid; grid-template-columns: 2fr 1fr 1fr; gap: 8px; } .grid.two { grid-template-columns: 2fr 1fr; } .grid label { display: grid; gap: 4px; color: var(--dim); font-size: 13.5px; }
  .row { display: flex; justify-content: space-between; gap: 20px; align-items: center; } .row .lbl { display: grid; } .row small { color: var(--dim); font-size: 13px; } .row b { font-weight: 500; }
  .port { width: 76px; } .ok { color: var(--go-ink); } .warn { color: var(--warn); }
</style>
