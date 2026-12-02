<script>
  import { initials, hue } from './lib.js'
  import { byNumber, byName, pictureOf, want, openCard } from './people.svelte.js'
  import Icon from './Icon.svelte'
  // Give a contact, or a number, or just a name; pictures appear only for a certain match.
  // `card` makes it open the contact card when clicked.
  let { name = '', number = '', contact = null, size = 40, group = false, card = false } = $props()
  const who = $derived(group ? null : contact ?? (number ? byNumber(number) : byName(name)))
  const src = $derived(group ? '' : pictureOf(who, number))
  const clickable = $derived(card && !group && (who || number))
  $effect(() => { if (who) want(who) })
  function go(e) { e.stopPropagation(); openCard(who, number, name) }
</script>
{#snippet face()}
  {#if src}<img {src} alt="" />{:else if group}<Icon name="people" size={size * 0.52} />{:else if initials(name)}{initials(name)}{:else}<Icon name="phone" size={size * 0.48} />{/if}
{/snippet}
{#if clickable}
  <span class="av click" role="button" tabindex="0" title={who ? 'Show contact' : 'Add to contacts'} aria-label={who ? `Show ${who.name || 'contact'}` : 'Add to contacts'} style="--h:{hue(name)};width:{size}px;height:{size}px;font-size:{size * 0.38}px"
    onclick={go} onkeydown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); go(e) } }}>{@render face()}</span>
{:else}<span class="av" style="--h:{hue(name)};width:{size}px;height:{size}px;font-size:{size * 0.38}px" aria-hidden="true">{@render face()}</span>{/if}
<style>
  .av { flex: none; display: inline-grid; place-items: center; border-radius: 50%; overflow: hidden; font-weight: 600; background: hsl(var(--h) 55% var(--av-bg)); color: hsl(var(--h) 45% var(--av-ink)); } img { width: 100%; height: 100%; object-fit: cover; display: block; }
  .click { cursor: pointer; } .click:hover { box-shadow: 0 0 0 2px var(--accent); } .click:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
</style>
