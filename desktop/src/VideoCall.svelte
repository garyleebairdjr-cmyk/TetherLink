<script>
  // The incoming-call screen and the call screen for video and audio calls with contacts.
  import { app, saveConfig, call } from './state.svelte.js'
  import { vc, surfaces, acceptCall, declineCall, hangUp, setMic, setCam, pickCamera, listCameras, duration, toggleShare, endShare, startGroup } from './video.svelte.js'
  import GroupCall from './GroupCall.svelte'
  import CallDetails from './CallDetails.svelte'
  import Avatar from './Avatar.svelte'
  import Icon from './Icon.svelte'
  let remote = $state(), self = $state(), remoteVideo = $state(), selfVideo = $state(), stage = $state(), shareCanvas = $state(), shareVideo = $state()
  let full = $state(false), devices = $state(null), menu = $state(false), info = $state(false)
  let pos = $state({ right: 16, bottom: 96 }), drag = null
  const c = $derived(vc.call)
  const i = $derived(vc.incoming)
  const secs = $derived(c?.since ? Math.floor((app.now - c.since) / 1000) : 0)
  const browser = $derived(vc.info?.engine === 'browser')
  $effect(() => { if (c?.group) return; surfaces.remote = remote ?? null; surfaces.self = self ?? null; surfaces.remoteVideo = remoteVideo ?? null; surfaces.selfVideo = selfVideo ?? null; surfaces.share = shareCanvas ?? null; surfaces.shareVideo = shareVideo ?? null })
  const sh = $derived(c?.share)
  // The other side's share fills the call; their camera becomes a small tile with their name.
  const showShare = $derived(sh?.remote === 'on' && sh.viewing)
  const shareNote = $derived(sh && sh.note && (sh.remote === 'asking' || app.now - sh.noteAt < 6000) ? sh.note : '')
  $effect(() => { if (!c) { full = false; menu = false } })
  async function openMenu() {
    menu = !menu
    if (menu) { listCameras(); devices = await call('audio_devices') }
  }
  async function useSpeaker(name) { await saveConfig({ call_speaker: name }); call('vc_sound_again') }
  async function useMic(name) { await saveConfig({ call_mic: name }); call('vc_sound_again') }
  function toggleFull() {
    full = !full
    if (full) stage?.requestFullscreen?.().catch(() => {}); else if (document.fullscreenElement) document.exitFullscreen().catch(() => {})
  }
  // The self-view can be dragged anywhere in the call screen; it stays inside.
  function down(e) { drag = { x: e.clientX, y: e.clientY, ...pos }; e.currentTarget.setPointerCapture(e.pointerId) }
  function move(e) {
    if (!drag || !stage) return
    const r = stage.getBoundingClientRect()
    pos = { right: Math.max(8, Math.min(r.width - 168, drag.right - (e.clientX - drag.x))), bottom: Math.max(8, Math.min(r.height - 110, drag.bottom - (e.clientY - drag.y))) }
  }
  function keys(e) {
    if (e.target.matches?.('input, textarea, select')) return
    if (i && !c) {
      if (e.key === 'Enter') { e.preventDefault(); acceptCall(e.shiftKey || i.kind === 'audio') }
      else if (e.key === 'Escape') { e.preventDefault(); declineCall() }
      return
    }
    if (!c || e.ctrlKey && !e.shiftKey || e.altKey || e.metaKey) return
    const k = e.key.toLowerCase()
    if (k === 'm') setMic(!c.mic)
    else if (k === 'v' && !c.audioOnly) setCam(!c.cam)
    else if (k === 'f') toggleFull()
    else if (k === 's' && c.phase === 'connected') toggleShare()
    else if (e.ctrlKey && e.shiftKey && k === 'h') hangUp()
    else return
    e.preventDefault()
  }
  const reduceMotion = typeof matchMedia !== 'undefined' && matchMedia('(prefers-reduced-motion: reduce)').matches
</script>
<svelte:window onkeydown={keys} />
{#if i && !c}
  <div class="ring" class:flash={!reduceMotion} role="alertdialog" aria-modal="true" aria-labelledby="ring-who" aria-describedby="ring-what">
    <Avatar name={i.name} size={112} />
    <h1 id="ring-who">{i.name}</h1>
    {#if i.conf}<p id="ring-what">Invites you to a group call{#if i.conf.count} with {i.conf.count} {i.conf.count === 1 ? 'person' : 'people'}{/if}{#if i.conf.names?.length}: {i.conf.names.join(', ')}{/if}</p>
    {:else}<p id="ring-what">{i.kind === 'audio' ? 'Audio call' : 'Video call'} · Tether Link contact</p>{/if}
    <div class="answer">
      {#if i.kind !== 'audio'}<button class="big go" onclick={() => acceptCall(false)}><Icon name="video" size={26} /><span>Answer</span></button>{/if}
      <button class="big go" onclick={() => acceptCall(true)}><Icon name="phone" size={26} /><span>{i.kind === 'audio' ? 'Answer' : 'Audio only'}</span></button>
      <button class="big end" onclick={declineCall}><Icon name="x" size={26} /><span>Decline</span></button>
    </div>
    <p class="keys">Enter answers{#if i.kind !== 'audio'}, Shift+Enter answers without camera{/if}, Esc declines.</p>
  </div>
{/if}
{#if c && !c.group}
  <div class="call" class:full bind:this={stage} role="region" aria-label={`Call with ${c.name}`}>
    {#if sh.mine === 'on'}
      <div class="sharing" role="status"><span class="dot" aria-hidden="true"></span> You are sharing your screen with {c.name}<button onclick={endShare}>Stop sharing</button></div>
    {:else if sh.mine === 'asking'}
      <div class="sharing asking" role="status">Choose a window or screen in the system's window, or cancel there.</div>
    {/if}
    <div class="top">
      <span class="lock" title="Encrypted end to end. The keys are bound to the identities you paired, and only your two devices have them."><Icon name="lock" size={16} /> Encrypted</span>
      <b>{c.name}</b>
      <span aria-live="polite">{c.since && c.phase === 'connected' && !c.hold ? duration(secs) : c.words}</span>
      {#if c.path && c.phase === 'connected'}<span class="dim">{c.path}</span>{/if}
    </div>
    <div class="area">
    {#if sh.remote === 'on'}
      <div class="share" class:hide={!sh.viewing} role="img" aria-label={`${c.name}'s screen`}>
        {#if browser}<video bind:this={shareVideo} autoplay playsinline muted></video>{:else}<canvas bind:this={shareCanvas}></canvas>{/if}
        <span class="label">{c.name}’s screen</span>
        <button class="viewbtn" onclick={() => (sh.viewing = false)} title="Hide the share here; {c.name} keeps sharing">Stop viewing</button>
      </div>
      {#if !sh.viewing}<button class="chip" onclick={() => (sh.viewing = true)}><Icon name="screen" size={16} /> {c.name} is sharing their screen · View</button>{/if}
    {/if}
    {#if shareNote}<div class="note" role="status" aria-live="polite">{shareNote}</div>{/if}
    <div class="remote" class:tile={showShare}>
      {#if browser}<video bind:this={remoteVideo} autoplay playsinline class:hide={!c.remote.cam || c.audioOnly}></video>
      {:else}<canvas bind:this={remote} class:hide={!c.remote.cam || c.audioOnly || c.phase !== 'connected'} aria-label={`${c.name}'s camera`}></canvas>{/if}
      {#if !c.remote.cam || c.audioOnly || c.phase !== 'connected'}<div class="still"><Avatar name={c.name} size={showShare ? 48 : 120} />{#if !showShare}<p>{c.phase !== 'connected' ? c.words : c.remote.cam ? '' : c.remote.slow ? `${c.name}’s pictures are paused: their connection is too slow. Sound continues.` : `${c.name}’s camera is off`}</p>{/if}</div>{/if}
      {#if showShare}<span class="label">{c.name}</span>{/if}
      {#if !c.remote.mic && c.phase === 'connected'}<span class="badge"><Icon name="micoff" size={16} /> {c.name} is muted</span>{/if}
    </div>
    </div>
    {#if !c.audioOnly}
      <div class="self" style:right="{pos.right}px" style:bottom="{pos.bottom}px" class:off={!c.cam} onpointerdown={down} onpointermove={move} onpointerup={() => (drag = null)} role="img" aria-label="Your camera, drag to move">
        {#if browser}<video bind:this={selfVideo} autoplay playsinline muted></video>{:else}<canvas bind:this={self}></canvas>{/if}
        {#if !c.cam}<span>Camera off</span>{/if}
      </div>
    {/if}
    <div class="bar" role="toolbar" aria-label="Call controls">
      <button class="ctl" class:offc={!c.mic} aria-pressed={!c.mic} onclick={() => setMic(!c.mic)} title="Mute (M)"><Icon name={c.mic ? 'mic' : 'micoff'} size={24} /><span>{c.mic ? 'Mute' : 'Unmute'}</span></button>
      {#if !c.audioOnly}<button class="ctl" class:offc={!c.cam} aria-pressed={!c.cam} onclick={() => setCam(!c.cam)} title="Camera (V)"><Icon name={c.cam ? 'video' : 'videooff'} size={24} /><span>{c.cam ? 'Camera off' : 'Camera on'}</span></button>{/if}
      <button class="ctl" class:live={sh.mine === 'on'} aria-pressed={sh.mine === 'on'} disabled={c.phase !== 'connected' || sh.mine === 'asking'} onclick={toggleShare} title={sh.mine === 'on' ? 'Stop sharing (S)' : 'Share a window or your screen (S). The system asks which.'}><Icon name="screen" size={24} /><span>{sh.mine === 'on' ? 'Stop sharing' : sh.mine === 'asking' ? 'Choosing…' : 'Share screen'}</span></button>
      {#if !browser}<button class="ctl" disabled={c.phase !== 'connected'} onclick={() => startGroup(c.room)} title="Add people: this call becomes a group call"><Icon name="people" size={24} /><span>Add people</span></button>{/if}
      <button class="ctl" aria-expanded={menu} onclick={openMenu} title="Camera, microphone and speaker"><Icon name="gear" size={24} /><span>Devices</span></button>
      {#if !c.audioOnly}<button class="ctl" aria-pressed={full} onclick={toggleFull} title="Full screen (F)"><Icon name="full" size={24} /><span>{full ? 'Exit full screen' : 'Full screen'}</span></button>{/if}
      <button class="ctl hang" onclick={hangUp} title="Hang up (Ctrl+Shift+H)"><Icon name="phone" size={24} /><span>Hang up</span></button>
    </div>
    {#if menu}
      <div class="menu" role="dialog" aria-label="Devices">
        {#if !c.audioOnly && !browser}<label>Camera<select value={vc.devices.cam} onchange={(e) => pickCamera(e.target.value)}><option value="">Default</option>{#each vc.devices.cams as d}<option value={d.id}>{d.label}</option>{/each}</select></label>{/if}
        {#if devices && !devices.unsupported}
          <label>Microphone<select value={app.settings?.config.call_mic ?? ''} onchange={(e) => useMic(e.target.value)}><option value="">System default</option>{#each devices.mics as d}<option value={d.name}>{d.label}</option>{/each}</select></label>
          <label>Speaker<select value={app.settings?.config.call_speaker ?? ''} onchange={(e) => useSpeaker(e.target.value)}><option value="">System default</option>{#each devices.speakers as d}<option value={d.name}>{d.label}</option>{/each}</select></label>
        {/if}
        {#if c.stats}<p class="dim">Round trip {c.stats.rttMs ?? '–'} ms{#if c.stats.jitterMs != null} · sound buffer {c.stats.jitterMs} ms{/if}{#if c.stats.bweKbps} · {c.stats.bweKbps} kbit/s{/if}</p>{/if}
        {#if !browser}<button class="link" aria-expanded={info} onclick={() => { info = !info; menu = false }}>Call details…</button>{/if}
      </div>
    {/if}
    {#if info}<CallDetails close={() => (info = false)} />{/if}
  </div>
{/if}
<GroupCall />
<style>
  .link { background: none; border: 0; color: #a9c4ff; text-decoration: underline; padding: 6px 0; min-height: 36px; font-size: 14px; text-align: left; }
  .ring { position: fixed; inset: 0; z-index: 20; background: var(--ink-panel); color: #fff; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 10px; }
  .ring h1 { margin: 8px 0 0; font-size: 32px; } .ring p { margin: 0; opacity: .85; }
  .flash { animation: flash 1.2s ease-in-out infinite alternate; }
  @keyframes flash { from { background: var(--ink-panel); } to { background: #2f3f9a; } }
  .answer { display: flex; gap: 22px; margin-top: 26px; }
  .big { border: 0; border-radius: 22px; min-width: 112px; padding: 16px 18px; display: grid; justify-items: center; gap: 6px; color: #fff; font-size: 16px; font-weight: 600; }
  .go { background: var(--go); } .end { background: var(--end); } .keys { font-size: 13px; margin-top: 18px !important; }
  .call { position: fixed; inset: 0; z-index: 15; background: #10131d; color: #fff; display: flex; flex-direction: column; }
  .top { display: flex; gap: 14px; align-items: center; padding: 12px 18px; font-size: 15px; } .top .dim { opacity: .7; font-size: 13px; }
  .lock { display: inline-flex; gap: 4px; align-items: center; background: #ffffff1a; border-radius: 99px; padding: 3px 10px; font-size: 13px; }
  .area { flex: 1; position: relative; display: grid; grid-template: minmax(0, 1fr) / minmax(0, 1fr); min-height: 0; overflow: hidden; }
  .remote { position: relative; display: grid; grid-template: minmax(0, 1fr) / minmax(0, 1fr); place-items: center; min-height: 0; overflow: hidden; grid-area: 1 / 1; }
  .remote.tile { position: absolute; left: 16px; top: 16px; width: 240px; height: 135px; border-radius: 12px; overflow: hidden; background: #222; box-shadow: 0 4px 16px #0008; z-index: 2; }
  .share { grid-area: 1 / 1; position: relative; display: grid; grid-template: minmax(0, 1fr) / minmax(0, 1fr); place-items: center; min-height: 0; overflow: hidden; background: #000; }
  .share canvas, .share video { width: 100%; height: 100%; object-fit: contain; }
  .label { position: absolute; left: 8px; bottom: 8px; background: #000a; border-radius: 6px; padding: 2px 8px; font-size: 13px; }
  .share .label { left: 16px; bottom: 16px; font-size: 14px; }
  .viewbtn { position: absolute; right: 16px; top: 16px; border: 0; border-radius: 10px; padding: 8px 12px; background: #000b; color: #fff; }
  .chip { position: absolute; right: 16px; top: 16px; z-index: 3; border: 0; border-radius: 99px; padding: 8px 14px; background: #ffffff26; color: #fff; display: inline-flex; gap: 6px; align-items: center; }
  .note { position: absolute; left: 50%; top: 16px; transform: translateX(-50%); z-index: 3; background: #000c; border-radius: 99px; padding: 8px 16px; font-size: 15px; }
  .sharing { display: flex; gap: 10px; align-items: center; justify-content: center; background: #c62828; color: #fff; font-weight: 600; padding: 8px 12px; }
  .sharing.asking { background: #6b4b00; font-weight: 500; }
  .sharing button { border: 0; border-radius: 8px; padding: 6px 12px; background: #fff; color: #c62828; font-weight: 700; }
  .dot { width: 10px; height: 10px; border-radius: 50%; background: #fff; }
  .live { background: #c62828; }
  .remote canvas, .remote video { max-width: 100%; max-height: 100%; width: 100%; height: 100%; object-fit: contain; } .hide { display: none; }
  .still { position: absolute; display: grid; justify-items: center; gap: 12px; } .still p { margin: 0; font-size: 18px; }
  .badge { position: absolute; left: 16px; bottom: 16px; background: #000a; border-radius: 99px; padding: 4px 10px; display: inline-flex; gap: 6px; align-items: center; }
  .self { position: absolute; width: 160px; height: 100px; border-radius: 12px; overflow: hidden; background: #222; box-shadow: 0 4px 16px #0008; cursor: grab; touch-action: none; display: grid; place-items: center; }
  .self canvas, .self video { width: 100%; height: 100%; object-fit: cover; transform: scaleX(-1); } .self.off canvas, .self.off video { display: none; } .self span { font-size: 13px; opacity: .8; }
  .bar { display: flex; justify-content: center; gap: 14px; padding: 14px; background: #0006; }
  .ctl { border: 0; border-radius: 16px; min-width: 88px; min-height: 64px; padding: 8px 10px; background: #ffffff1f; color: #fff; display: grid; justify-items: center; gap: 4px; font-size: 13px; }
  .ctl:hover:not(:disabled) { background: #ffffff33; } .ctl:focus-visible { outline: 3px solid #8fa0ff; } .ctl:disabled { opacity: .4; }
  .offc { background: #fff; color: #10131d; } .hang { background: var(--end); } .hang :global(svg) { transform: rotate(135deg); }
  .menu { position: absolute; bottom: 100px; left: 50%; transform: translateX(-50%); background: var(--panel); color: var(--ink); border-radius: 14px; padding: 14px; display: grid; gap: 10px; min-width: 320px; box-shadow: 0 8px 30px #0008; }
  .menu label { display: grid; gap: 4px; font-size: 14px; } .menu .dim { color: var(--dim); font-size: 13px; margin: 0; }
</style>
