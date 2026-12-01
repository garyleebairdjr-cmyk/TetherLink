<script>
  import { initials, hue } from './lib.js'
  import Icon from './Icon.svelte'
  let { name = '', size = 40, group = false } = $props()
</script>
<span class="av" style="--h:{hue(name)};width:{size}px;height:{size}px;font-size:{size * 0.38}px" aria-hidden="true">
  {#if group}<Icon name="people" size={size * 0.52} />{:else if initials(name)}{initials(name)}{:else}<Icon name="phone" size={size * 0.48} />{/if}
</span>
<style>
  .av { flex: none; display: inline-grid; place-items: center; border-radius: 50%; font-weight: 600; background: hsl(var(--h) 55% var(--av-bg)); color: hsl(var(--h) 45% var(--av-ink)); }
</style>
