// llmx plugin for Claude Code: one command, /llmx.
//   commands/llmx.ts      /llmx subcommands (same words as the CLI)
//   commands/args.ts      argument splitting, redaction, terminal handover
//   panes/stats.tsx       /llmx stats
//   panes/accounts.tsx    /llmx sw
//   lib/cli.ts            calls to the llmx binary
//   lib/state.ts          state the panes draw
//   lib/format.ts         formatting helpers

import type { Register } from 'claude-code'

import { registerCommand, spec } from './commands/llmx'
import { locate, refresh } from './lib/cli'
import { registerAccounts } from './panes/accounts'
import { registerStats } from './panes/stats'

// Panes currently open: refreshed every few seconds while any is.
const open = new Set<string>()

export const register: Register = on => {
  on('session.start', async ($, e, next) => {
    await locate($)
    await $.command.register(spec)
    // While a pane is open: redraw every 4s, live Claude limits every 30s.
    let ticks = 0
    $.clock.every(4000, () => {
      if (open.size === 0) return
      ticks = (ticks + 1) % 8
      void refresh($, { probe: ticks === 0 })
    })
    return next(e)
  })

  on('ui.close', async ($, e, next) => {
    open.delete(e.id)
    return next(e)
  }).catch(($, e, next) => (next.called ? undefined : next(e)))

  registerCommand(on, open)
  registerStats(on)
  registerAccounts(on)
}
