<script>
  let { label, note = '', on, change, disabled = false } = $props()
</script>
<label class:disabled><span><b>{label}</b>{#if note}<small>{note}</small>{/if}</span><input type="checkbox" role="switch" checked={on} {disabled} onchange={async (e) => { const el = e.target; await change(el.checked); el.checked = on }} /></label>
<style>
  label { display: flex; justify-content: space-between; align-items: center; gap: 20px; padding: 12px 0; cursor: pointer; } span { display: grid; } b { font-weight: 500; } small { color: var(--dim); font-size: 13px; } .disabled { opacity: .5; }
  input { appearance: none; flex: none; width: 42px; height: 24px; margin: 0; border: 0; border-radius: 99px; background: var(--track); padding: 0; position: relative; cursor: pointer; transition: background .15s; } input::after { content: ''; position: absolute; top: 3px; left: 3px; width: 18px; height: 18px; border-radius: 50%; background: #fff; transition: transform .15s; } input:checked { background: var(--accent); } input:checked::after { transform: translateX(18px); }
  @media (prefers-reduced-motion: reduce) { input, input::after { transition: none; } }
</style>
