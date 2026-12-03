<script>
  // Adding a video contact: show this device's code, find one nearby, or use a link or address.
  import { vc, pairClose, pairWith, findNearby, codeAnswer, pairOpen } from './video.svelte.js'
  let tab = $state('show'), text = $state('')
  const p = $derived(vc.pair)
  $effect(() => { if (tab === 'show' && !p?.qr && !p?.busy && !p?.code) pairOpen() })
  function keys(e) { if (e.key === 'Escape') pairClose() }
</script>
<svelte:window onkeydown={keys} />
<div class="veil"><div class="dialog" role="dialog" aria-modal="true" aria-labelledby="vp-title">
  <h2 id="vp-title">Add a video contact</h2>
  {#if p?.code}
    <p><b>{p.code.name || 'Someone'}</b> wants to add you. Do both screens show this code?</p>
    <p class="code" aria-label="Pairing code">{p.code.code.slice(0, 3)} {p.code.code.slice(3)}</p>
    {#if p.code.sent}<p class="dim">Waiting for the other person to confirm…</p>
    {:else}<div class="row"><button onclick={() => codeAnswer(false)}>No, cancel</button><button class="primary" onclick={() => codeAnswer(true)}>They match</button></div>{/if}
  {:else}
    <div class="seg" role="tablist">{#each [['show', 'Show my code'], ['nearby', 'Nearby'], ['enter', 'Enter link or address']] as [k, t]}<button role="tab" class:on={tab === k} aria-selected={tab === k} onclick={() => { tab = k; if (k === 'nearby') findNearby() }}>{t}</button>{/each}</div>
    {#if tab === 'show'}
      <p>On the other device, open Tether Link, go to Video calls, choose Add contact, and scan this code, or choose Nearby. This window stays open until they are added.</p>
      {#if p?.qr}<img class="qr" src={p.qr} alt="Pairing code for scanning" />{/if}
      {#if p?.addrs?.length}<p class="dim">Or, on the other device, enter this address: <b>{p.addrs[0]}</b></p>{/if}
      <p class="dim">Anyone who scans the code while it shows here can add you, so close it when you are done.</p>
    {:else if tab === 'nearby'}
      <p>Devices on this network with their Add contact window open.</p>
      {#if p?.nearby === 'looking'}<p class="dim">Looking…</p>
      {:else if p?.nearby?.length}
        {#each p.nearby as n}<button class="pick" disabled={!!p.busy} onclick={() => pairWith('code', n.addr)}><b>{n.name}</b><span class="dim">{n.addr}</span></button>{/each}
      {:else if p?.nearby}<p class="dim">Nobody found. Make sure the other device shows its code, then <button class="link" onclick={findNearby}>look again</button>.</p>{/if}
    {:else}
      <form onsubmit={(e) => { e.preventDefault(); pairWith(text.startsWith('tetherlink://') ? 'link' : 'code', text.trim()) }}>
        <label>The link they sent you, or the address their screen shows
          <input bind:value={text} placeholder="tetherlink://peer?… or 192.0.2.10:47111" autocomplete="off" /></label>
        <button class="primary" disabled={!text.trim() || !!p?.busy}>{p?.busy ? 'Connecting…' : 'Add'}</button>
      </form>
      <p class="dim">A link adds them at once. An address shows a six-digit code on both screens to compare first.</p>
    {/if}
    {#if p?.busy && !p?.code}<p class="dim">Connecting…</p>{/if}
  {/if}
  {#if p?.error}<p class="warn" role="alert">{p.error}</p>{/if}
  <div class="row end"><button onclick={pairClose}>Close</button></div>
</div></div>
<style>
  .veil { position: fixed; inset: 0; background: #0009; display: grid; place-items: center; z-index: 7; }
  .dialog { background: var(--panel); border-radius: 16px; padding: 22px; width: min(480px, 92vw); display: flex; flex-direction: column; gap: 10px; }
  h2 { margin: 0; } p { margin: 0; } .dim { color: var(--dim); font-size: 14px; } .warn { color: var(--warn); }
  .qr { width: 260px; height: 260px; align-self: center; background: #fff; padding: 8px; border-radius: 8px; }
  .code { font-size: 38px; letter-spacing: 4px; text-align: center; font-variant-numeric: tabular-nums; }
  .row { display: flex; gap: 8px; justify-content: flex-end; }
  .pick { display: flex; justify-content: space-between; border: 1px solid var(--line); background: none; border-radius: 10px; padding: 10px 12px; }
  form { display: flex; flex-direction: column; gap: 8px; } label { display: grid; gap: 4px; } input { padding: 8px; }
  .link { border: 0; background: none; color: var(--accent); padding: 0; }
</style>
