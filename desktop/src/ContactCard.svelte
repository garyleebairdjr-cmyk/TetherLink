<script>
  import { confirm } from './state.svelte.js'
  import { card, closeCard } from './people.svelte.js'
  import ContactPanel from './ContactPanel.svelte'
  import Icon from './Icon.svelte'
  const close = () => closeCard(confirm)
</script>
{#if card.open}<div class="veil" onpointerdown={(e) => { if (e.target === e.currentTarget) close() }} role="presentation">
  <div class="sheet" role="dialog" tabindex="-1" aria-modal="true" aria-label="Contact" onkeydown={(e) => { if (e.key === 'Escape') { e.stopPropagation(); close() } }}>
    <button class="icon x" aria-label="Close" onclick={close}><Icon name="x" /></button>
    <ContactPanel close={() => (card.open = false)} />
  </div>
</div>{/if}
<style>
  .veil { position: fixed; inset: 0; background: #0009; display: grid; place-items: center; z-index: 4; }
  .sheet { position: relative; width: min(560px, 94vw); max-height: 92vh; overflow-y: auto; border-radius: 16px; }
  .x { position: absolute; top: 10px; right: 10px; z-index: 1; }
</style>
