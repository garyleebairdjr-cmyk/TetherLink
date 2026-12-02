<script>
  import { app, call, confirm } from './state.svelte.js'
  import { when } from './lib.js'
  import Avatar from './Avatar.svelte'
  let replies = $state({})
  async function reply(n) {
    const text = (replies[n.key] ?? '').trim()
    if (text && (await call('notif_reply', { key: n.key, text })) !== undefined) replies[n.key] = ''
  }
</script>
<div class="page"><div class="top"><h1>Notifications</h1>{#if app.status.notifs.length}<button onclick={async () => { if (await confirm(`Dismiss all ${app.status.notifs.length} notifications on your phone? This is like Clear all on the phone; ongoing ones stay.`, 'Dismiss all')) call('notif_dismiss_all') }}>Dismiss all</button>{/if}</div>
  {#each [...app.status.notifs].sort((a, b) => b.time - a.time) as n (n.key)}
    <article><Avatar name={n.app} />
      <div class="mid"><div class="row"><span class="dim">{n.app}</span><span class="dim">{when(n.time)}</span></div>
        <b>{n.title}</b><div class="text">{n.text}</div>
        <div class="acts">{#if n.reply}<input bind:value={replies[n.key]} placeholder="Reply" aria-label="Reply" onkeydown={(e) => e.key === 'Enter' && reply(n)} /><button class="primary" onclick={() => reply(n)}>Reply</button>{/if}
          <button onclick={() => call('notif_dismiss', { key: n.key })}>Dismiss</button></div></div></article>
  {:else}<p class="dim">{app.status.via ? 'Nothing right now. Notifications on your phone appear here.' : 'Your phone is not connected.'}</p>{/each}
</div>
<style>
  .top { display: flex; justify-content: space-between; align-items: center; }
  article { display: flex; gap: 14px; background: var(--panel); border: 1px solid var(--line); border-radius: 14px; padding: 14px 16px; } .mid { flex: 1; min-width: 0; display: grid; gap: 4px; } .row { display: flex; justify-content: space-between; } .text { white-space: pre-wrap; overflow-wrap: anywhere; } .acts { display: flex; gap: 8px; margin-top: 6px; }
</style>
