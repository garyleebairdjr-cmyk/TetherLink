<script>
  // Decline and the three ways to answer. `big` is the incoming-call screen; otherwise the call bar.
  import { app, act, answer, answerWays } from './state.svelte.js'
  import Icon from './Icon.svelte'
  let { c, big = false } = $props()
  const ways = $derived(answerWays(c))
  const pick = $derived(app.settings?.config.answer_with ?? 'ask')
  let sent = $state('')
  $effect(() => { if (c.state !== 'ringing') sent = '' })
  async function go(how) { sent = how; if ((await answer(how)) === undefined) sent = '' }
</script>
<div class="answer" class:big role="group" aria-label="Answer the call">
  <button class="pill end" onclick={() => act('decline')}><Icon name="phone" size={18} /> Decline</button>
  {#each ways as w (w.how)}
    <button class="pill" class:go={!w.why && (pick === w.how || (pick === 'ask' && big))} class:def={pick === w.how}
      disabled={!!w.why || !!sent} title={w.why || (pick === w.how ? 'Your default' : '')} aria-describedby={w.why ? 'why-' + w.how : undefined}
      onclick={() => go(w.how)}><Icon name={w.icon} size={18} /> {sent === w.how ? 'Answering…' : big ? w.label : w.short}</button>
  {/each}
</div>
{#if big}
  {#each ways.filter((w) => w.why) as w (w.how)}<p class="why" id={'why-' + w.how}>{w.label}: {w.why}.</p>{/each}
{/if}
<style>
  .answer { display: flex; gap: 8px; flex-wrap: wrap; justify-content: flex-end; } .big { flex-direction: column; align-items: stretch; width: 100%; max-width: 300px; margin-top: 16px; }
  .pill { border: 0; border-radius: 99px; padding: 8px 16px; background: #ffffff24; color: #fff; display: inline-flex; gap: 8px; align-items: center; justify-content: center; white-space: nowrap; }
  .big .pill { background: var(--soft); color: var(--ink); padding: 12px 18px; font-size: 15px; } .big .end { order: 9; margin-top: 8px; }
  .go, .big .go { background: var(--go); color: #fff; } .end, .big .end { background: var(--end); color: #fff; } .def { outline: 2px solid #fff; outline-offset: 1px; } .big .def { outline-color: var(--go); }
  .pill:disabled { opacity: .45; cursor: not-allowed; }
  .why { color: var(--warn); font-size: 13px; margin: 4px 0 0; max-width: 300px; }
</style>
