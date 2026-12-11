// /llmx <subcommand>: the same words as the llmx CLI in a terminal.
//   /llmx dash [5h|1d|7d|30d|all]   usage pane (Esc closes)
//   /llmx sw                         pick a Claude account (Esc closes)
//   /llmx sw <profile> | next        switch now, mid-session
//   /llmx sw <tool> <profile>        codex / gemini / agy / opencode / cursor
//   /llmx login <tool> --profile <name>
//   /llmx api <preset> --api-key <key> | --endpoint <url> --provider <name> --api-key <key>
//   anything else is passed to the CLI as is.

import type { EngineInterface, On } from 'claude-code'

import { refresh, run, runInTerminal, switchTo } from '../lib/cli'
import { DASH, isWindow, patchView, SW } from '../lib/state'
import { needsTerminal, redact, split } from './args'

export const NAME = 'llmx'

const HELP = [
  '/llmx dash [5h|1d|7d|30d|all]      usage per account / API key / model',
  '/llmx sw [<profile>|next]           switch Claude account now',
  '/llmx sw <tool> <profile>           switch codex / gemini / agy / opencode / cursor',
  '/llmx login <tool> --profile <name> sign a profile in',
  '/llmx api <preset> --api-key <key>  add an API key (--api-key - asks, hidden)',
  '/llmx profiles · status · route show · endpoint info · --help',
].join('\n')

export const spec = {
  name: NAME,
  description: 'llmx: dash (usage), sw (switch account), login, api, profiles',
  argumentHint: 'dash | sw <profile> | login <tool> --profile <name> | api …',
  immediate: true as const,
}

/** Opens a pane as a dialog that Esc closes; false where no surface places panes. */
async function openPane($: EngineInterface, id: string, title: string, open: Set<string>) {
  const r = await $.ui.open({ id, title, focus: true, closeOnEscape: true })
  if (r.isPlaced) open.add(id)
  return r.isPlaced
}

export function registerCommand(on: On, open: Set<string>) {
  on('command.run', { command: NAME }, async ($, e) => {
    const args = split(e.args)
    const [sub, ...rest] = args

    if (!sub || sub === 'help') return { text: HELP }

    if (sub === 'dash') {
      const w = rest[0]
      if (isWindow(w)) await patchView($, { window: w })
      await refresh($)
      if (await openPane($, DASH, 'llmx · usage', open)) return { text: 'Usage dashboard open (Esc closes).' }
      return { text: (await run($, ['dash', '--plain', ...rest.map(x => (isWindow(x) ? `--window=${x}` : x))])).text }
    }

    if (sub === 'sw' && rest.length === 0) {
      await refresh($)
      if (await openPane($, SW, 'llmx · switch account', open)) return { text: 'Pick an account (Esc closes).' }
      return { text: (await run($, ['profiles'])).text }
    }

    const [only] = rest
    if (sub === 'sw' && rest.length === 1 && only) return { text: await switchTo($, only) }

    if (needsTerminal(args)) {
      const ok = await runInTerminal($, args).catch(() => null)
      await refresh($)
      if (ok === null) return { text: `This needs a terminal. Run it there: llmx ${redact(args)}` }
      return { text: ok ? `llmx ${redact(args)}: done.` : `llmx ${redact(args)}: did not finish.` }
    }

    const r = await run($, args)
    await refresh($)
    return { text: r.text || (r.ok ? 'done' : 'failed') }
  }).catch(($, e, next) => (next.called ? undefined : { text: `llmx failed here; run it in a terminal: llmx ${redact(split(e.args))}` }))
}
