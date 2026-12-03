<script>
  // Video calls: people who use Tether Link on their own computer or phone. No accounts: each
  // contact was added by pairing once, in person or with a link sent some other way.
  import { onMount } from 'svelte'
  import { vc, loadVideo, startCall, pairOpen, rename, setVerified, removeContact, startGroup, joinWithLink } from './video.svelte.js'
  import { demo } from './backend.js'
  import { dayLabel } from './lib.js'
  import Avatar from './Avatar.svelte'
  import Icon from './Icon.svelte'
  import VideoPair from './VideoPair.svelte'
  let open = $state(null), editing = $state(false), newName = $state(''), joinLink = $state(''), joinName = $state(globalThis.localStorage?.getItem('tl.joinName') ?? '')
  function join(e) { e.preventDefault(); globalThis.localStorage?.setItem('tl.joinName', joinName.trim()); joinWithLink(joinLink, joinName.trim() || 'Guest'); joinLink = '' }
  const sel = $derived(vc.contacts.find((c) => c.fp === open) ?? null)
  onMount(loadVideo)
  const RESULT = { answered: 'Answered', declined: 'Declined', busy: 'Busy', 'no-answer': 'No answer', offline: 'Not online', lost: 'Connection lost', verify: 'Could not be verified', cancelled: 'Cancelled', hangup: 'Cancelled' }
  function startEdit() { newName = sel.name; editing = true }
  async function saveName() { if (newName.trim()) await rename(sel.fp, newName.trim()); editing = false }
  const groups = (s) => s.match(/.{1,5}/g) ?? []
</script>
<div class="video">
  <div class="left">
    <div class="head"><h1>Video calls</h1><button class="primary" onclick={pairOpen} disabled={demo}><Icon name="plus" size={18} /> Add contact</button></div>
    {#if !demo && vc.info?.engine !== 'browser'}
      <div class="group">
        <button onclick={() => startGroup()} disabled={!!vc.call}><Icon name="people" size={18} /> Start a group call</button>
        <form onsubmit={join}>
          <input bind:value={joinLink} placeholder="Paste an invite link" aria-label="Invite link" />
          <input bind:value={joinName} placeholder="Your name" maxlength="64" aria-label="Your name, shown in the call" />
          <button disabled={!joinLink.trim() || !!vc.call}>Join</button>
        </form>
      </div>
    {/if}
    {#if demo}<p class="note">Video calls are not part of the demo.</p>
    {:else if vc.info?.error}<p class="note warn">Others cannot reach this computer for calls: {vc.info.error}</p>{/if}
    <div class="rows" role="list">
      {#each vc.contacts as c (c.fp)}
        <div class="person" class:on={open === c.fp} role="listitem">
          <button class="who" onclick={() => { open = c.fp; editing = false }} aria-label={`${c.name}, details`}>
            <Avatar name={c.name} />
            <span class="mid"><span class="name">{c.name}{#if c.verified}<span class="ok" title="Safety number checked"><Icon name="shield" size={14} /></span>{/if}</span>
              <span class="sub">{c.linked ? 'Online now' : 'Tether Link contact'} · {c.short}</span></span>
          </button>
          <button class="round" title={`Video call ${c.name}`} aria-label={`Video call ${c.name}`} disabled={!!vc.call} onclick={() => startCall(c, 'video')}><Icon name="video" size={20} /></button>
          <button class="round" title={`Audio call ${c.name}`} aria-label={`Audio call ${c.name}`} disabled={!!vc.call} onclick={() => startCall(c, 'audio')}><Icon name="phone" size={20} /></button>
        </div>
      {:else}
        <p class="empty">{vc.loaded ? 'No video contacts yet. Add someone who uses Tether Link on their computer or Android phone: you pair once, then you can call each other directly.' : 'Loading…'}</p>
      {/each}
    </div>
    {#if vc.log.length}
      <h2>Recent</h2>
      <div class="rows log">
        {#each vc.log.slice(0, 20) as r, i (i)}
          <div class="logrow"><Icon name={r.dir === 'in' ? (r.result === 'answered' ? 'in' : 'missed') : 'out'} size={14} />
            <span class="name">{r.name}</span><span class="sub">{r.kind === 'audio' ? 'Audio' : 'Video'} · {RESULT[r.result] ?? r.result}{#if r.result === 'answered' && r.end > r.start} · {Math.round((r.end - r.start) / 60000)} min{/if}</span>
            <span class="sub">{dayLabel(r.start)} {new Date(r.start).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })}</span></div>
        {/each}
      </div>
    {/if}
  </div>
  <div class="right">
    {#if sel}
      <div class="card">
        <Avatar name={sel.name} size={72} />
        {#if editing}
          <form onsubmit={(e) => { e.preventDefault(); saveName() }} class="rename"><input bind:value={newName} maxlength="64" aria-label="Name" /><button class="primary">Save</button><button type="button" onclick={() => (editing = false)}>Cancel</button></form>
        {:else}<h2>{sel.name} <button class="link" onclick={startEdit}>Rename</button></h2>{/if}
        <div class="acts"><button class="primary" disabled={!!vc.call} onclick={() => startCall(sel, 'video')}><Icon name="video" size={18} /> Video call</button><button disabled={!!vc.call} onclick={() => startCall(sel, 'audio')}><Icon name="phone" size={18} /> Audio call</button></div>
        <h3>Safety number</h3>
        <p class="dim">Calls with {sel.name} are encrypted end to end, with keys only your two devices have. To be sure nobody is in between, compare this number with the one on {sel.name}’s screen, in person or on a call where you recognise each other.</p>
        <p class="safety" aria-label="Safety number">{#each groups(sel.safety) as g}<span>{g}</span>{/each}</p>
        <label class="check"><input type="checkbox" checked={sel.verified} onchange={(e) => setVerified(sel.fp, e.target.checked)} /> I compared the numbers and they match</label>
        <p class="dim">Short fingerprint: <code>{sel.short}</code>{#if vc.info?.short} · this device: <code>{vc.info.short}</code>{/if}</p>
        <button class="danger" onclick={() => { removeContact(sel); open = null }}>Remove contact</button>
      </div>
    {:else}
      <div class="hint"><Icon name="video" size={40} /><p>Pick a contact to call, rename, check the safety number or remove.</p>
        {#if vc.info?.engine === 'browser'}<p class="dim">On this system video calls use the window’s own WebRTC. This has been built but not yet tested on Windows or macOS.</p>{/if}</div>
    {/if}
  </div>
</div>
{#if vc.pair}<VideoPair />{/if}
<style>
  .video { flex: 1; display: flex; min-width: 0; }
  .left { width: 380px; flex: none; border-right: 1px solid var(--line); padding: 18px; display: flex; flex-direction: column; gap: 10px; overflow: auto; }
  .head { display: flex; justify-content: space-between; align-items: center; } h1 { margin: 0; font-size: 22px; } h2 { font-size: 15px; margin: 12px 0 0; }
  .head button { display: inline-flex; gap: 6px; align-items: center; }
  .person { display: flex; align-items: center; gap: 6px; border-radius: 12px; } .person.on, .person:hover { background: var(--soft); }
  .who { flex: 1; display: flex; gap: 10px; align-items: center; border: 0; background: none; padding: 8px; text-align: left; min-width: 0; }
  .mid { display: grid; min-width: 0; } .name { font-weight: 600; display: inline-flex; gap: 4px; align-items: center; } .sub { color: var(--dim); font-size: 13px; }
  .ok { color: var(--go-ink); display: inline-flex; }
  .round { width: 44px; height: 44px; border-radius: 99px; border: 0; background: var(--accent-soft); color: var(--accent); display: grid; place-items: center; flex: none; }
  .round:disabled { opacity: .4; }
  .logrow { display: grid; grid-template-columns: 18px 1fr; column-gap: 8px; padding: 6px 4px; font-size: 14px; } .logrow .sub { grid-column: 2; }
  .empty, .note { color: var(--dim); } .warn { color: var(--warn); }
  .right { flex: 1; padding: 24px; overflow: auto; display: flex; justify-content: center; }
  .card { max-width: 520px; width: 100%; display: flex; flex-direction: column; gap: 10px; align-items: flex-start; }
  .acts { display: flex; gap: 8px; } .acts button { display: inline-flex; gap: 6px; align-items: center; padding: 10px 16px; }
  .safety { display: grid; grid-template-columns: repeat(4, auto); gap: 6px 18px; font-family: ui-monospace, monospace; font-size: 20px; margin: 0; }
  .dim { color: var(--dim); font-size: 14px; margin: 0; } .check { display: flex; gap: 8px; align-items: center; }
  .rename { display: flex; gap: 6px; } .link { border: 0; background: none; color: var(--accent); font-size: 14px; }
  .group { display: grid; gap: 6px; } .group > button { display: inline-flex; gap: 6px; align-items: center; justify-self: start; }
  .group form { display: flex; gap: 6px; } .group input { flex: 1; min-width: 0; }
  .hint { color: var(--dim); text-align: center; align-self: center; max-width: 360px; }
</style>
