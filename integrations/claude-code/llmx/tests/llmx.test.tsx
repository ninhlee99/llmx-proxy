import { expect, test } from 'claude-code/testing'

import { missing, needsTerminal, redact, split } from '../hooks/commands/args'

test('arguments split like a shell', async () => {
  expect(split('sw work')).toEqual(['sw', 'work'])
  expect(split(`api --endpoint "https://x.y/v1" --provider 'my p'`)).toEqual(['api', '--endpoint', 'https://x.y/v1', '--provider', 'my p'])
  expect(split('  ')).toEqual([])
})

test('keys never reach the transcript', async () => {
  expect(redact(['api', 'openrouter', '--api-key', 'sk-or-123'])).toBe('api openrouter --api-key ****')
  expect(redact(['api', 'openrouter', '--api-key', '-'])).toBe('api openrouter --api-key -')
})

test('login without a profile says how, instead of failing in the terminal', async () => {
  expect(missing(['login', 'claude'])).toMatch(/<profile>/)
  expect(missing(['login'])).toMatch(/Usage/)
  expect(missing(['login', 'claude', '--profile', 'w'])).toBeNull()
  expect(missing(['login', 'claude', 'w'])).toBeNull()
  expect(missing(['login', 'claude', '--snapshot'])).toMatch(/<profile>/)
  expect(missing(['sw', 'w'])).toBeNull()
  expect(missing(['logout', 'claude'])).toMatch(/logout <claude.*<profile>/)
  expect(missing(['logout', 'claude', 'ninz'])).toBeNull()
  expect(missing(['logout', 'claude', '--profile', 'ninz'])).toBeNull()
})

test('interactive steps get the terminal', async () => {
  expect(needsTerminal(['login', 'codex', '--profile', 'w'])).toBe(true)
  expect(needsTerminal(['login', 'codex', '--profile', 'w', '--snapshot'])).toBe(false)
  expect(needsTerminal(['login', 'codex', '--profile', 'w', '--current-as', 'old'])).toBe(true)
  expect(needsTerminal(['login', 'cursor', '--profile', 'w', '--api-key', 'k'])).toBe(false)
  expect(needsTerminal(['api', 'groq', '--api-key', '-'])).toBe(true)
  expect(needsTerminal(['sw', 'work'])).toBe(false)
})

const STATS = {
  window: '5h',
  generated_at: 0,
  totals: { requests: 3, input: 1200, output: 300, cache_read: 0, cache_write: 0 },
  groups: [
    {
      provider: 'claude', kind: 'anthropic', account: 'work', subscription: true, active: true, status: 'ok',
      cooldown_until: null, reason: null,
      meters: [{ name: '5h', used: 0.42, reset: null, source: 'upstream' }],
      totals: { requests: 3, input: 1200, output: 300, cache_read: 0, cache_write: 0 },
      rows: [{ provider: 'claude', account: 'work', model: 'claude-opus-5-5', requests: 3, input: 1200, output: 300, cache_read: 0, cache_write: 0, last_used: 0 }],
    },
    {
      provider: 'claude', kind: 'anthropic', account: 'home', subscription: true, active: false, status: 'cooldown',
      cooldown_until: 2000000000, reason: 'HTTP 429', meters: [], totals: { requests: 0, input: 0, output: 0, cache_read: 0, cache_write: 0 }, rows: [],
    },
  ],
}

const pane = (requestId: string) =>
  ({
    plugin: 'llmx',
    component: 'Pane',
    requestId,
    props: { title: 't', isFocused: true, bodyColumns: 100, placement: 'dock', scroll: { offset: 0, bodyRows: 30 }, view: {} },
  }) as const

test('stats shows limits and one line per model, grouped by account', async ($, on) => {
  on('state.get', () => ({ value: { value: { shape: 'view-2', value: { stats: STATS, error: null, window: '5h' } }, version: 1 } }))
  for (const surface of ['terminal', 'desktop'] as const) {
    const ui = await $.ui.mount({ ...pane('llmx-stats'), surface })
    expect((await ui.find({ type: 'Text', text: /claude-opus-5-5/ }))?.text).toMatch(/1\.2k/)
    expect(await ui.find({ type: 'Text', text: /limited until/ })).toBeTruthy()
    expect(await ui.find({ type: 'Text', text: /42%/ })).toBeTruthy()
    await ui.unmount()
  }
})

test('sw lists the Claude accounts as buttons', async ($, on) => {
  on('state.get', () => ({ value: { value: { shape: 'view-2', value: { stats: STATS, error: null, window: '5h' } }, version: 1 } }))
  const ui = await $.ui.mount({ ...pane('llmx-sw'), surface: 'terminal' })
  expect(await ui.find({ type: 'Button', key: 'acc-work' })).toBeTruthy()
  expect(await ui.find({ type: 'Button', key: 'acc-home' })).toBeTruthy()
  await ui.unmount()
})
