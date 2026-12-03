<script>
  import { onMount } from 'svelte'
  import { app, call, start, openCalls, btAnswer, pairEnd, undoNow, btCallsOff } from './state.svelte.js'
  import Contacts from './Contacts.svelte'
  import ContactCard from './ContactCard.svelte'
  import { event as peopleEvent, loadLocal } from './people.svelte.js'
  import Chats from './Chats.svelte'
  import Calls from './Calls.svelte'
  import Notifs from './Notifs.svelte'
  import Settings from './Settings.svelte'
  import Pair from './Pair.svelte'
  import CallBar from './CallBar.svelte'
  import BtCalls from './BtCalls.svelte'
  import Icon from './Icon.svelte'
  import Video from './Video.svelte'
  import VideoCall from './VideoCall.svelte'
  import { vc, videoEvent, loadVideo, selftest } from './video.svelte.js'
  import { demo } from './backend.js'
  // A reminder that this is the fictional phone, in development builds only and never in screenshots.
  const demoTag = demo && import.meta.env.DEV && !new URLSearchParams(location.search).has('shots')
  import { follow, primary } from './notifs.svelte.js'
  let chats = $state()
  const unread = $derived(app.threads.reduce((n, t) => n + (t.unread > 0 ? 1 : 0), 0))
  const busy = $derived(app.status.call?.state === 'ringing' || app.status.call?.state === 'active')
  const nav = $derived([['chats', 'Chats', 'chat', unread], ['calls', 'Calls', 'phone', 0], ['contacts', 'Contacts', 'people', 0], ['video', 'Video', 'video', vc.incoming ? 1 : 0], ['notifs', 'Notifications', 'bell', app.status.notifs.length]])
  const go = (v) => (v === 'calls' ? openCalls() : (app.view = v))
  // Video calls need no phone, so that view stays reachable before one is paired.
  const pairing = $derived(app.pairStep || app.code || (!app.status.peer && !['settings', 'video'].includes(app.view)))

  function keys(e) {
    if (e.key === 'Escape' && app.ask) { app.ask.done(false); return }
    if (e.ctrlKey && e.key === 'k') { e.preventDefault(); if (app.view !== 'chats') app.view = 'chats'; setTimeout(() => chats?.focusSearch()) }
    else if (e.ctrlKey && e.key === 'n') { e.preventDefault(); app.view = 'new'; app.current = null }
    else if (e.ctrlKey && e.key === 'd') { e.preventDefault(); openCalls() }
    // By key position too, so Caps Lock and other layouts still quit.
    else if (e.ctrlKey && !e.altKey && (e.key.toLowerCase() === 'q' || e.code === 'KeyQ')) { e.preventDefault(); call('quit') }
    else if (e.altKey && (e.key === 'ArrowDown' || e.key === 'ArrowUp')) { e.preventDefault(); chats?.step(e.key === 'ArrowDown' ? 1 : -1) }
    else if (e.key === 'Escape' && app.view !== 'chats') app.view = 'chats'
  }
  onMount(() => { loadLocal(); loadVideo().then(selftest) })
  onMount(() => start((e) => {
    chats?.event(e)
    peopleEvent(e)
    videoEvent(e)
    if (e.t === 'open') {
      const t = app.threads.find((t) => t.id === e.thread)
      // A phone notification goes where its best link goes, such as its chat.
      const n = e.key && app.status.notifs.find((n) => n.key === e.key)
      const link = n && primary(n)
      if (t) { app.view = 'chats'; setTimeout(() => chats?.open(t)) } else if (link) follow(link, n); else app.view = 'notifs'
    }
  }))
</script>
<svelte:window onkeydown={keys} />
{#if app.status.updated}<div class="update"><span>A new version of Tether Link is installed.</span><button onclick={() => call('restart')}>Restart now</button></div>{/if}
{#if busy && !(app.view === 'calls' && app.status.call.state === 'active')}<CallBar />{/if}
{#if busy && btCallsOff()}<div class="btcalls"><BtCalls /></div>{/if}
<main>
  <nav aria-label="Main">
    {#each nav as [v, label, icon, n]}<button class:on={app.view === v || (v === 'chats' && app.view === 'new')} aria-current={app.view === v ? 'page' : undefined} onclick={() => { if (app.pairStep) pairEnd(); go(v) }}><span class="ic"><Icon name={icon} size={22} />{#if n}<b>{n > 99 ? '99+' : n}</b>{/if}</span>{label}</button>{/each}
    <span class="gap"></span>
    <button class:on={app.view === 'settings'} onclick={() => { if (app.pairStep) pairEnd(); app.view = 'settings' }}><span class="ic"><Icon name="gear" size={22} /></span>Settings</button>
    <button class="link-state" class:up={app.status.via} title={app.status.peer ?? ''} onclick={() => (app.view = 'settings')}><span class="ic"><Icon name={app.status.via === 'bluetooth' ? 'bt' : 'wifi'} size={20} /></span>{app.status.via ? 'Connected' : app.status.peer ? 'Offline' : 'No phone'}</button>
  </nav>
  {#if pairing}<Pair />
  {:else if app.view === 'calls'}<Calls />
  {:else if app.view === 'contacts'}<Contacts />
  {:else if app.view === 'video'}<Video />
  {:else if app.view === 'notifs'}<Notifs />
  {:else if app.view === 'settings'}<Settings />{/if}
  <!-- Kept alive so a draft survives switching views. -->
  <div class="chats" hidden={pairing || !['chats', 'new'].includes(app.view)}><Chats bind:this={chats} /></div>
</main>
<ContactCard />
<VideoCall />
{#if demoTag}<div class="demotag" title="Fictional data. Remove ?demo, or start without --demo, for the real phone.">Demo</div>{/if}
{#if app.ask}<div class="veil"><div class="dialog" role="alertdialog" aria-modal="true" aria-label={app.ask.text}><p>{app.ask.text}</p><div><button onclick={() => app.ask.done(false)}>Cancel</button><button class="danger" onclick={() => app.ask.done(true)}>{app.ask.yes}</button></div></div></div>{/if}
{#if app.bt?.code}<div class="veil"><div class="dialog" role="alertdialog" aria-modal="true" aria-label="Bluetooth pairing code"><p><b>{app.bt.name || 'A device'}</b> wants to pair by Bluetooth. Does it show this code?</p><p class="btcode">{app.bt.code.slice(0, 3)} {app.bt.code.slice(3)}</p><div><button onclick={() => btAnswer(false)}>No, cancel</button><button class="primary" onclick={() => btAnswer(true)}>They match</button></div></div></div>{/if}
{#if app.toast}<div class="toast" role="status"><span>{app.toast}</span>{#if app.undo}<button onclick={undoNow}>{app.undoLabel ?? 'Undo'}</button>{/if}</div>{/if}
<style>
  main { flex: 1; display: flex; min-height: 0; } .chats { flex: 1; display: flex; min-width: 0; min-height: 0; } .chats[hidden] { display: none; }
  nav { width: 98px; flex: none; background: var(--rail); border-right: 1px solid var(--line); display: flex; flex-direction: column; align-items: stretch; padding: 14px 8px; gap: 6px; }
  .demotag { position: fixed; right: 10px; bottom: 10px; z-index: 50; background: var(--warn); color: #fff; font-size: 11px; font-weight: 600; padding: 2px 8px; border-radius: 6px; opacity: .85; pointer-events: none; }
  nav button { border: 0; background: none; padding: 6px 0; display: grid; justify-items: center; gap: 3px; font-size: 12px; color: var(--dim); border-radius: 10px; } nav .ic { position: relative; padding: 5px 16px; border-radius: 99px; display: grid; } nav button:hover .ic { background: var(--soft); } nav .on { color: var(--accent); font-weight: 600; } nav .on .ic { background: var(--accent-soft) !important; }
  nav .ic b { position: absolute; top: -3px; right: 2px; min-width: 18px; border-radius: 99px; background: var(--end); color: #fff; font-weight: 600; font-size: 11px; line-height: 18px; padding: 0 5px; text-align: center; } .gap { flex: 1; } .up { color: var(--go-ink) !important; }
  .update { display: flex; gap: 14px; justify-content: center; align-items: center; padding: 8px; background: var(--accent); color: var(--on-accent); } .update button { color: var(--ink); }
  .btcalls { padding: 8px 16px 0; }
  .toast button { background: none; border: 0; color: var(--accent-soft); font-weight: 600; padding: 2px 4px; text-decoration: underline; }
  .veil { position: fixed; inset: 0; background: #0009; display: grid; place-items: center; z-index: 7; } .dialog { background: var(--panel); border-radius: 16px; padding: 22px; width: min(420px, 90vw); } .dialog p { margin: 0 0 18px; } .dialog div { display: flex; justify-content: flex-end; gap: 8px; }
  .btcode { font-size: 38px; letter-spacing: 4px; text-align: center; font-variant-numeric: tabular-nums; }
  .toast { display: flex; gap: 14px; align-items: center; z-index: 9; position: fixed; bottom: 24px; left: 50%; transform: translateX(-50%); max-width: 80vw; background: var(--ink-panel); color: #fff; padding: 10px 18px; border-radius: 12px; box-shadow: 0 6px 24px #0004; }
</style>
