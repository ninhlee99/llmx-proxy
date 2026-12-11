// Every action goes through the llmx CLI: one source of truth, the same
// words in a terminal and in /llmx.

import type { EngineInterface } from 'claude-code'

import type { Stats } from '../../types'
import { patchView, readView } from './state'

let bin = 'llmx'

/** Finds the binary once per session (PATH, then ~/.cargo/bin). */
export async function locate($: EngineInterface) {
  const found = await $.process
    .run(['/bin/sh', '-c', 'command -v llmx || { [ -x "$HOME/.cargo/bin/llmx" ] && echo "$HOME/.cargo/bin/llmx"; }'])
    .catch(() => null)
  const path = found?.stdout.trim().split('\n')[0]
  if (path) bin = path
}

/** Runs llmx and returns its output text. */
export async function run($: EngineInterface, args: string[]) {
  const r = await $.process.run([bin, ...args], { timeoutMs: 20000 })
  return { ok: r.exitCode === 0, text: (r.exitCode === 0 ? r.stdout : r.stderr || r.stdout).trim() }
}

/** Runs llmx with the terminal handed to it (interactive login, hidden prompts). */
export async function runInTerminal($: EngineInterface, args: string[]) {
  const r = await $.process.run([bin, ...args], { terminal: true })
  return r.exitCode === 0
}

/** Reloads the numbers the panes draw. */
export async function refresh($: EngineInterface) {
  const { window } = await readView($)
  try {
    const r = await $.process.run([bin, 'stats', '--json', '--window', window], { timeoutMs: 15000 })
    if (r.exitCode !== 0) throw new Error(r.stderr.trim() || `llmx exited ${r.exitCode}`)
    const stats = JSON.parse(r.stdout) as Stats
    await patchView($, { stats, error: null })
  } catch (err) {
    await patchView($, { error: String((err as Error)?.message ?? err) })
  }
}

/** Switch the Claude account (or `next`), then refresh. */
export async function switchTo($: EngineInterface, profile: string) {
  const r = await run($, ['sw', profile])
  await refresh($)
  return r.text
}
