<script>
  import { initials, hue } from './lib.js'
  import { byNumber, byName, pictureOf, want } from './people.svelte.js'
  import Icon from './Icon.svelte'
  // Give a contact, or a number, or just a name; pictures appear only for a certain match.
  let { name = '', number = '', contact = null, size = 40, group = false } = $props()
  const who = $derived(group ? null : contact ?? (number ? byNumber(number) : byName(name)))
  const src = $derived(group ? '' : pictureOf(who, number))
  $effect(() => { if (who) want(who) })
</script>
<span class="av" style="--h:{hue(name)};width:{size}px;height:{size}px;font-size:{size * 0.38}px" aria-hidden="true">
  {#if src}<img {src} alt="" />{:else if group}<Icon name="people" size={size * 0.52} />{:else if initials(name)}{initials(name)}{:else}<Icon name="phone" size={size * 0.48} />{/if}
</span>
<style>
  .av { flex: none; display: inline-grid; place-items: center; border-radius: 50%; overflow: hidden; font-weight: 600; background: hsl(var(--h) 55% var(--av-bg)); color: hsl(var(--h) 45% var(--av-ink)); } img { width: 100%; height: 100%; object-fit: cover; display: block; }
</style>
