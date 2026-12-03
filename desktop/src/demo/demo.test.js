// Demo mode must answer every command the interface sends, or a screen breaks only in screenshots.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync, readdirSync } from 'node:fs'

const dir = new URL('..', import.meta.url)
const sources = readdirSync(dir).filter((f) => /\.(svelte|js)$/.test(f) && !f.endsWith('.test.js')).map((f) => readFileSync(new URL(f, dir), 'utf8'))
const demo = readFileSync(new URL('demo.js', import.meta.url), 'utf8')

test('demo answers every command', () => {
  const used = new Set(sources.flatMap((s) => [...s.matchAll(/\b(?:call|invoke)\('([a-z_]+)'/g)].map((m) => m[1])))
  const answered = new Set([...demo.matchAll(/(?:^ {2}|, )([a-z_]+):/gm)].map((m) => m[1]))
  const missing = [...used].filter((c) => !answered.has(c))
  assert.ok(used.size > 30, `found only ${used.size} commands; the pattern may be out of date`)
  assert.deepEqual(missing, [])
})
