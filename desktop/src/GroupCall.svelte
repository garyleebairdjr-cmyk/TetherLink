<script>
  // The call screen of a group call: a tile for each person (and one for each shared screen),
  // the people panel (who is in, the waiting room, invites, host controls) and the chat.
  import { app, call } from './state.svelte.js'
  import { vc, surfaces, hangUp, setMic, setCam, duration, toggleShare, endShare, inviteToGroup, makeLink, revokeLinks, admit, removeMember, lockRoom, useServer,
    setWaitingRoom, muteEveryone, endForAll, sendChat, saveChat, raiseHand, setVolume, setGroupSounds, nameOf } from './video.svelte.js'
  import Avatar from './Avatar.svelte'
  import Icon from './Icon.svelte'
  import CallDetails from './CallDetails.svelte'
  let selfCanvas = $state(), stageEl = $state()
  let cams = $state({}), shares = $state({})
  let panel = $state(''), layout = $state('grid'), pinned = $state(''), full = $state(false)
  let link = $state(null), minutes = $state(60), draft = $state(''), chatList = $state(), volumeFor = $state('')
  const c = $derived(vc.call)
  const conf = $derived(vc.conf)
  const secs = $derived(c?.since ? Math.floor((app.now - c.since) / 1000) : 0)
  const me = $derived(conf?.me ?? '')
  const legOf = (fp) => Object.values(vc.legs).find((l) => l.fp === fp)
  const others = $derived((conf?.members ?? []).filter((m) => !m.me))
  // Shared screens, newest first: the newest takes the stage unless something is pinned.
  let shareOrder = $state([])
  $effect(() => {
    const on = Object.values(vc.legs).filter((l) => l.share === 'on' && l.viewing).map((l) => l.fp)
    const kept = shareOrder.filter((f) => on.includes(f))
    const fresh = on.filter((f) => !kept.includes(f))
    if (fresh.length || kept.length !== shareOrder.length) shareOrder = [...fresh, ...kept]
  })
  const tiles = $derived([
    ...shareOrder.map((fp) => ({ key: 'share:' + fp, fp, share: true })),
    { key: 'me', fp: me, mine: true },
    ...others.map((m) => ({ key: 'cam:' + m.fp, fp: m.fp })),
  ])
  const stageKey = $derived(
    (pinned && tiles.some((t) => t.key === pinned) && pinned) ||
    (shareOrder[0] ? 'share:' + shareOrder[0] : '') ||
    (layout === 'speaker' && vc.speaking ? 'cam:' + vc.speaking : ''))
  const cols = $derived(Math.ceil(Math.sqrt(tiles.length)))
  const hands = $derived(Object.entries(vc.hands).filter(([, up]) => up).map(([fp]) => fp))
  const mine = $derived(!!vc.hands[me])
  const n = $derived(conf?.members?.length ?? 1)
  // The tiles' canvases, by leg, for the decoders.
  $effect(() => {
    const t = {}
    for (const l of Object.values(vc.legs)) if (l.leg != null) t[l.leg] = { cam: cams[l.fp] ?? null, share: shares[l.fp] ?? null }
    surfaces.tiles = t
    surfaces.self = selfCanvas ?? null
  })
  $effect(() => { if (panel === 'chat') vc.unread = 0 })
  $effect(() => { vc.chat.length; if (chatList) setTimeout(() => chatList && (chatList.scrollTop = chatList.scrollHeight)) })
  const member = (fp) => conf?.members?.find((m) => m.fp === fp)
  const label = (fp) => (fp === me ? 'You' : nameOf(fp))
  const invitable = $derived(vc.contacts.filter((x) => !conf?.members?.some((m) => m.fp === x.fp)))
  async function newLink() { link = await makeLink(Number(minutes)) }
  async function copyLink() { try { await navigator.clipboard.writeText(link.link); app.toast = 'Link copied.' } catch { /* not allowed */ } }
  async function send(e) { e.preventDefault(); if (await sendChat(draft)) draft = '' }
  function toggleFull(el) {
    if (document.fullscreenElement) { document.exitFullscreen().catch(() => {}); full = false }
    else { (el ?? stageEl)?.requestFullscreen?.().catch(() => {}); full = true }
  }
  function keys(e) {
    if (!c?.group || e.target.matches?.('input, textarea, select')) return
    if (e.ctrlKey && !e.shiftKey || e.altKey || e.metaKey) return
    const k = e.key.toLowerCase()
    if (k === 'm') setMic(!c.mic)
    else if (k === 'v' && !c.audioOnly) setCam(!c.cam)
    else if (k === 's' && c.phase === 'connected') toggleShare()
    else if (k === 'h' && !e.ctrlKey) raiseHand(!mine)
    else if (k === 'f') toggleFull()
    else if (e.ctrlKey && e.shiftKey && k === 'h') hangUp()
    else return
    e.preventDefault()
  }
  const until = (ms) => { const m = Math.round((ms - app.now) / 60000); return m >= 120 ? `${Math.round(m / 60)} h` : `${Math.max(1, m)} min` }
</script>
<svelte:window onkeydown={keys} />
{#snippet tile(t, big)}
  {@const l = t.mine ? null : legOf(t.fp)}
  {@const m = member(t.fp)}
  <div class="tile" class:big class:speaking={!t.share && vc.speaking === t.fp && !t.mine} class:sharetile={t.share}
    role="group" aria-label={t.share ? `${label(t.fp)}’s screen` : t.mine ? 'Your camera' : `${label(t.fp)}${m?.guest ? ', guest' : ''}`}>
    {#if t.share}
      <canvas bind:this={shares[t.fp]}></canvas>
    {:else if t.mine}
      <canvas class="mirror" bind:this={selfCanvas} class:hide={!c.cam || c.audioOnly}></canvas>
      {#if !c.cam || c.audioOnly}<div class="still"><Avatar name="You" size={big ? 96 : 56} /></div>{/if}
    {:else}
      <canvas bind:this={cams[t.fp]} class:hide={!l?.connected || !l?.remote.cam || c.audioOnly}></canvas>
      {#if !l?.connected || !l?.remote.cam || c.audioOnly}<div class="still"><Avatar name={label(t.fp)} size={big ? 96 : 56} />{#if !l?.connected}<p>Connecting…</p>{:else if l?.remote.slow}<p>Paused: slow connection</p>{/if}</div>{/if}
    {/if}
    <span class="name">
      {#if vc.hands[t.fp] && !t.share}<span class="hand" title="Hand raised"><Icon name="hand" size={14} /></span>{/if}
      {t.share ? `${label(t.fp)}’s screen` : label(t.fp)}
      {#if m?.guest && !t.share}<span class="tag">guest</span>{/if}
      {#if m?.host && !t.share}<span class="tag">host</span>{/if}
      {#if !t.share && (t.mine ? !c.mic : l && !l.remote.mic)}<Icon name="micoff" size={14} />{/if}
    </span>
    <span class="acts">
      <button title={stageKey === t.key && pinned === t.key ? 'Unpin' : 'Pin: keep this one large'} aria-pressed={pinned === t.key} onclick={() => (pinned = pinned === t.key ? '' : t.key)}><Icon name="pin" size={15} /></button>
      {#if t.share}<button title="Full screen" onclick={(e) => toggleFull(e.currentTarget.closest('.tile'))}><Icon name="full" size={15} /></button>
        <button title="Stop viewing; they keep sharing" onclick={() => { if (l) l.viewing = false }}><Icon name="x" size={15} /></button>{/if}
      {#if !t.mine && !t.share}<button title="Volume on this computer" aria-expanded={volumeFor === t.fp} onclick={() => (volumeFor = volumeFor === t.fp ? '' : t.fp)}><Icon name="speaker" size={15} /></button>{/if}
    </span>
    {#if volumeFor === t.fp && l}
      <label class="vol">Volume for you only <input type="range" min="0" max="2" step="0.05" value={l.gain ?? 1} oninput={(e) => setVolume(t.fp, Number(e.target.value))} aria-label={`${label(t.fp)}’s volume on this computer`} />
        <button onclick={() => setVolume(t.fp, (l.gain ?? 1) === 0 ? 1 : 0)}>{(l.gain ?? 1) === 0 ? 'Unmute' : 'Mute for me'}</button></label>
    {/if}
  </div>
{/snippet}
{#if c?.group}
  <div class="call" role="region" aria-label="Group call">
    {#if c.share.mine === 'on'}
      <div class="sharing" role="status"><span class="dot" aria-hidden="true"></span> You are sharing your screen with everyone in the call<button onclick={endShare}>Stop sharing</button></div>
    {:else if c.share.mine === 'asking'}
      <div class="sharing asking" role="status">Choose a window or screen in the system's window, or cancel there.</div>
    {/if}
    <div class="top">
      {#if conf?.mode === 'sfu'}
        <span class="lock" title="Through the group-call server. Every picture and sound is encrypted end to end with the call's key before it leaves this computer; the server forwards what it cannot read. It does see who is in the call, when, and how much each person sends."><Icon name="lock" size={16} /> Encrypted · through the server</span>
      {:else}
        <span class="lock" title="Encrypted end to end: each person's media goes directly to each other person, encrypted with keys only the devices in the call have. No server sees it."><Icon name="lock" size={16} /> Encrypted</span>
      {/if}
      <b>Group call · {n} {n === 1 ? 'person' : 'people'}</b>
      {#if conf?.locked}<span class="pill" title="Nobody new can join">Room locked</span>{/if}
      {#if conf?.hostLeft}<span class="pill" title="Nobody new can join">The host left</span>{/if}
      <span aria-live="polite">{c.since && c.phase === 'connected' ? duration(secs) : c.words || 'Connecting…'}</span>
      {#if hands.length}<span class="pill" role="status"><Icon name="hand" size={14} /> {hands.map(label).join(', ')}</span>{/if}
      {#if conf?.isHost && conf.waiting.length}<button class="pill warnp" onclick={() => (panel = 'people')}>{conf.waiting.length} waiting to join</button>{/if}
    </div>
    {#if vc.meshFull && conf?.isHost && conf?.mode === 'mesh'}
      <p class="meshwarn" role="alert">A call without a group-call server holds 4 people.
        {#if conf.sfuSet}<button class="small" onclick={useServer}>Move the call to the group-call server</button>{:else}Set one up in Settings > Connection to add more.{/if}</p>
    {/if}
    {#if n > (conf?.warnAt ?? 3) && conf?.mode === 'mesh'}
      <p class="meshwarn" role="note">With {n} people and no group-call server, your camera goes out {n - 1} times: about {(n - 1) * 1.2} Mbit/s of upload. Turn the camera off if the call stutters.</p>
    {/if}
    <div class="body">
      <div class="stage" bind:this={stageEl}>
        {#if stageKey}
          <div class="main">{@render tile(tiles.find((t) => t.key === stageKey), true)}</div>
          <div class="strip">{#each tiles.filter((t) => t.key !== stageKey) as t (t.key)}{@render tile(t, false)}{/each}</div>
        {:else}
          <div class="grid" style:grid-template-columns="repeat({cols}, minmax(0, 1fr))">{#each tiles as t (t.key)}{@render tile(t, false)}{/each}</div>
        {/if}
        {#each Object.values(vc.legs).filter((l) => l.share === 'on' && !l.viewing) as l (l.fp)}
          <button class="chip" onclick={() => (l.viewing = true)}><Icon name="screen" size={16} /> {label(l.fp)} is sharing · View</button>
        {/each}
      </div>
      {#if panel === 'people'}
        <aside class="side" aria-label="People">
          <h2>In the call</h2>
          <ul>
            {#each conf?.members ?? [] as m (m.fp)}
              <li><Avatar name={label(m.fp)} size={28} /><span class="who">{label(m.fp)}{#if m.guest} <span class="tag">guest</span>{/if}{#if m.host} <span class="tag">host</span>{/if}</span>
                {#if conf.isHost && !m.me}<button class="small danger" onclick={() => removeMember({ fp: m.fp, name: label(m.fp) })}>Remove</button>{/if}</li>
            {/each}
          </ul>
          {#if conf?.isHost}
            {#if conf.waiting.length}
              <h2>Waiting to join</h2>
              <ul>{#each conf.waiting as w (w.fp)}<li><Avatar name={w.name} size={28} /><span class="who">{w.name} <span class="tag">guest</span></span>
                <button class="small primary" onclick={() => admit(w.fp, true)}>Let in</button><button class="small" onclick={() => admit(w.fp, false)}>Refuse</button></li>{/each}</ul>
            {/if}
            <h2>Invite</h2>
            {#if invitable.length}
              <ul>{#each invitable as x (x.fp)}<li><Avatar name={x.name} size={28} /><span class="who">{x.name}</span><button class="small" onclick={() => inviteToGroup(x.fp)}>Call in</button></li>{/each}</ul>
            {:else}<p class="dim">All your video contacts are in the call, or you have none yet.</p>{/if}
            <div class="linkbox">
              <label>Invite link valid for <select bind:value={minutes}><option value={15}>15 minutes</option><option value={60}>1 hour</option><option value={480}>8 hours</option><option value={1440}>1 day</option><option value={10080}>7 days</option></select></label>
              <button onclick={newLink}><Icon name="link" size={16} /> New invite link</button>
              {#if link}
                <img src={link.qr} alt="QR code of the invite link" width="200" height="200" />
                <input readonly value={link.link} aria-label="Invite link" onfocus={(e) => e.target.select()} />
                <button onclick={copyLink}>Copy link</button>
                <p class="dim">Anyone with this link can ask to join until it expires{#if conf.waitingRoom}; you let each person in{/if}. It holds the room key: send it only to the people you invite.</p>
              {/if}
              {#if conf.invites.length}<p class="dim">{conf.invites.length} link{conf.invites.length === 1 ? '' : 's'} still valid (the last ends in {until(Math.max(...conf.invites.map((i) => i.expires)))}). <button class="link" onclick={() => { revokeLinks(); link = null }}>Revoke all links</button></p>{/if}
            </div>
            <h2>Room</h2>
            {#if conf.mode === 'mesh' && conf.sfuSet}
              <p class="dim">Up to 4 people connect to each other directly. To have up to 8 people, move the call to your group-call server. Everyone moves with it, phones too; a phone with an older Tether Link leaves.</p>
              <div class="row"><button onclick={useServer}>Move to the group-call server</button></div>
            {/if}
            <label class="check"><input type="checkbox" checked={conf.waitingRoom} onchange={(e) => setWaitingRoom(e.target.checked)} /> People with a link wait until I let them in</label>
            <label class="check"><input type="checkbox" checked={conf.locked} onchange={(e) => lockRoom(e.target.checked)} /> Lock the room: nobody new can join</label>
            <div class="row"><button onclick={muteEveryone}><Icon name="micoff" size={16} /> Mute everyone</button><button class="danger" onclick={endForAll}>End for everyone</button></div>
          {/if}
          <label class="check"><input type="checkbox" checked={vc.groupSounds} onchange={(e) => setGroupSounds(e.target.checked)} /> Sounds when people join or leave</label>
        </aside>
      {:else if panel === 'chat'}
        <aside class="side chat" aria-label="Chat">
          <h2>Chat</h2>
          <p class="dim">Encrypted to the people in the call. Not kept after the call unless you save it.</p>
          <div class="msgs" bind:this={chatList} role="log" aria-live="polite">
            {#each vc.chat as msg, i (i)}<div class="msg" class:mine={msg.mine}><b>{msg.name}</b> <span class="dim">{new Date(msg.ts).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })}</span><p>{msg.text}</p></div>
            {:else}<p class="dim">No messages yet.</p>{/each}
          </div>
          <form onsubmit={send}><input bind:value={draft} maxlength="2000" placeholder="Message everyone" aria-label="Message everyone" /><button class="primary" aria-label="Send"><Icon name="send" size={18} /></button></form>
          {#if vc.chat.length}<button class="link" onclick={saveChat}>Save the chat as a text file</button>{/if}
        </aside>
      {/if}
    </div>
    {#if panel === 'details'}<CallDetails close={() => (panel = '')} />{/if}
    <div class="bar" role="toolbar" aria-label="Call controls">
      <button class="ctl" class:offc={!c.mic} aria-pressed={!c.mic} onclick={() => setMic(!c.mic)} title="Mute (M)"><Icon name={c.mic ? 'mic' : 'micoff'} size={24} /><span>{c.mic ? 'Mute' : 'Unmute'}</span></button>
      {#if !c.audioOnly}<button class="ctl" class:offc={!c.cam} aria-pressed={!c.cam} onclick={() => setCam(!c.cam)} title="Camera (V)"><Icon name={c.cam ? 'video' : 'videooff'} size={24} /><span>{c.cam ? 'Camera off' : 'Camera on'}</span></button>{/if}
      <button class="ctl" class:live={c.share.mine === 'on'} aria-pressed={c.share.mine === 'on'} disabled={c.phase !== 'connected' || c.share.mine === 'asking'} onclick={toggleShare} title="Share a window or your screen (S)"><Icon name="screen" size={24} /><span>{c.share.mine === 'on' ? 'Stop sharing' : 'Share screen'}</span></button>
      <button class="ctl" aria-pressed={mine} onclick={() => raiseHand(!mine)} title="Raise hand (H)"><Icon name="hand" size={24} /><span>{mine ? 'Lower hand' : 'Raise hand'}</span></button>
      <button class="ctl" aria-pressed={layout === 'speaker'} onclick={() => (layout = layout === 'grid' ? 'speaker' : 'grid')} title="Grid, or the person talking large"><Icon name="grid" size={24} /><span>{layout === 'grid' ? 'Speaker view' : 'Grid view'}</span></button>
      <button class="ctl" aria-pressed={panel === 'people'} onclick={() => (panel = panel === 'people' ? '' : 'people')}><Icon name="people" size={24} /><span>People{#if conf?.isHost && conf.waiting.length} ({conf.waiting.length}){/if}</span></button>
      <button class="ctl" aria-pressed={panel === 'chat'} onclick={() => (panel = panel === 'chat' ? '' : 'chat')}><Icon name="chat" size={24} /><span>Chat{#if vc.unread} ({vc.unread}){/if}</span></button>
      <button class="ctl" aria-pressed={panel === 'details'} onclick={() => (panel = panel === 'details' ? '' : 'details')} title="Connection numbers for each person"><Icon name="gear" size={24} /><span>Details</span></button>
      <button class="ctl hang" onclick={hangUp} title="Leave the call (Ctrl+Shift+H)"><Icon name="phone" size={24} /><span>Leave</span></button>
    </div>
  </div>
{/if}
{#if vc.joining}
  <div class="veil"><div class="dialog" role="alertdialog" aria-modal="true" aria-label="Joining a group call">
    <p aria-live="polite">{vc.joining.words}</p>
    <div>{#if ['refused', 'cancelled'].includes(vc.joining.state)}<button onclick={() => (vc.joining = null)}>Close</button>{:else}<button onclick={() => { call('vc_conf_leave'); vc.joining = null }}>Cancel</button>{/if}</div>
  </div></div>
{/if}
<style>
  .call { position: fixed; inset: 0; z-index: 15; background: #10131d; color: #fff; display: flex; flex-direction: column; }
  .top { display: flex; gap: 12px; align-items: center; padding: 10px 18px; font-size: 15px; flex-wrap: wrap; }
  .lock, .pill { display: inline-flex; gap: 4px; align-items: center; background: #ffffff1a; border-radius: 99px; padding: 3px 10px; font-size: 13px; border: 0; color: #fff; }
  .warnp { background: #8a5a00; }
  .meshwarn { margin: 0 18px 6px; font-size: 13px; background: #6b4b00; border-radius: 8px; padding: 6px 10px; }
  .body { flex: 1; display: flex; min-height: 0; }
  .stage { flex: 1; position: relative; display: flex; flex-direction: column; min-width: 0; min-height: 0; padding: 8px; gap: 8px; }
  .grid { flex: 1; display: grid; gap: 8px; grid-auto-rows: minmax(0, 1fr); min-height: 0; }
  .main { flex: 1; display: grid; grid-template: minmax(0, 1fr) / minmax(0, 1fr); min-height: 0; }
  .strip { display: flex; gap: 8px; height: 120px; flex: none; overflow-x: auto; } .strip .tile { width: 200px; flex: none; }
  .tile { position: relative; background: #1d2130; border-radius: 12px; overflow: hidden; display: grid; grid-template: minmax(0, 1fr) / minmax(0, 1fr); place-items: center; min-height: 0; outline: 3px solid transparent; }
  .tile.speaking { outline-color: #6fd08c; }
  .tile.sharetile { background: #000; }
  .tile canvas { width: 100%; height: 100%; object-fit: contain; grid-area: 1 / 1; } .mirror { transform: scaleX(-1); } .hide { display: none; }
  .still { grid-area: 1 / 1; display: grid; justify-items: center; gap: 6px; } .still p { margin: 0; font-size: 14px; opacity: .8; }
  .name { position: absolute; left: 8px; bottom: 8px; background: #000b; border-radius: 6px; padding: 2px 8px; font-size: 13px; display: inline-flex; gap: 5px; align-items: center; max-width: calc(100% - 16px); }
  .tag { background: #ffffff2a; border-radius: 4px; padding: 0 5px; font-size: 11px; text-transform: lowercase; }
  .hand { color: #ffd35c; display: inline-flex; }
  .acts { position: absolute; right: 6px; top: 6px; display: flex; gap: 4px; opacity: 0; transition: opacity .15s; }
  .tile:hover .acts, .tile:focus-within .acts { opacity: 1; }
  .acts button { border: 0; border-radius: 8px; width: 30px; height: 30px; display: grid; place-items: center; background: #000b; color: #fff; }
  .acts button[aria-pressed='true'] { background: #3b4bb8; }
  .vol { position: absolute; right: 6px; top: 42px; background: #000d; border-radius: 10px; padding: 8px; display: grid; gap: 6px; font-size: 12px; z-index: 2; }
  .vol button { border: 0; border-radius: 6px; padding: 4px 8px; }
  .chip { position: absolute; right: 16px; top: 16px; z-index: 3; border: 0; border-radius: 99px; padding: 8px 14px; background: #ffffff26; color: #fff; display: inline-flex; gap: 6px; align-items: center; }
  .side { width: 340px; flex: none; background: var(--panel); color: var(--ink); overflow: auto; padding: 14px; display: flex; flex-direction: column; gap: 8px; }
  .side h2 { font-size: 15px; margin: 8px 0 0; } .side ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 6px; }
  .side li { display: flex; gap: 8px; align-items: center; } .who { flex: 1; min-width: 0; }
  .side .tag { background: var(--soft); color: var(--dim); }
  .small { padding: 4px 10px; font-size: 13px; }
  .linkbox { display: grid; gap: 6px; justify-items: start; } .linkbox input { width: 100%; font-size: 12px; } .linkbox img { background: #fff; border-radius: 8px; padding: 6px; }
  .check { display: flex; gap: 8px; align-items: center; font-size: 14px; }
  .row { display: flex; gap: 8px; flex-wrap: wrap; } .row button { display: inline-flex; gap: 6px; align-items: center; }
  .dim { color: var(--dim); font-size: 13px; margin: 0; } .link { border: 0; background: none; color: var(--accent); padding: 0; font-size: 13px; }
  .chat .msgs { flex: 1; overflow: auto; display: grid; align-content: start; gap: 8px; min-height: 120px; }
  .msg p { margin: 2px 0 0; white-space: pre-wrap; overflow-wrap: anywhere; } .msg.mine b { color: var(--accent); }
  .chat form { display: flex; gap: 6px; } .chat input { flex: 1; }
  .sharing { display: flex; gap: 10px; align-items: center; justify-content: center; background: #c62828; color: #fff; font-weight: 600; padding: 8px 12px; }
  .sharing.asking { background: #6b4b00; font-weight: 500; }
  .sharing button { border: 0; border-radius: 8px; padding: 6px 12px; background: #fff; color: #c62828; font-weight: 700; }
  .dot { width: 10px; height: 10px; border-radius: 50%; background: #fff; }
  .bar { display: flex; justify-content: center; gap: 12px; padding: 12px; background: #0006; flex-wrap: wrap; }
  .ctl { border: 0; border-radius: 16px; min-width: 84px; min-height: 62px; padding: 8px 10px; background: #ffffff1f; color: #fff; display: grid; justify-items: center; gap: 4px; font-size: 13px; }
  .ctl:hover:not(:disabled) { background: #ffffff33; } .ctl:focus-visible, .acts button:focus-visible { outline: 3px solid #8fa0ff; } .ctl:disabled { opacity: .4; }
  .ctl[aria-pressed='true'] { background: #3b4bb8; } .offc, .ctl.offc[aria-pressed='true'] { background: #fff; color: #10131d; }
  .live, .ctl.live[aria-pressed='true'] { background: #c62828; } .hang { background: var(--end); } .hang :global(svg) { transform: rotate(135deg); }
  @media (prefers-reduced-motion: reduce) { .acts { transition: none; } }
</style>
