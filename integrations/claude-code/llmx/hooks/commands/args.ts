// Splits `/llmx ...` arguments like a shell would (quotes kept together).

export function split(line: string): string[] {
  const out: string[] = []
  let cur = ''
  let quote: string | null = null
  let any = false
  for (const ch of line) {
    if (quote) {
      if (ch === quote) quote = null
      else cur += ch
    } else if (ch === '"' || ch === "'") {
      quote = ch
      any = true
    } else if (/\s/.test(ch)) {
      if (cur || any) out.push(cur)
      cur = ''
      any = false
    } else {
      cur += ch
    }
  }
  if (cur || any) out.push(cur)
  return out
}

/** Asks for something on the terminal: interactive logins, hidden key prompts. */
export function needsTerminal(args: string[]): boolean {
  const [cmd] = args
  if (cmd === 'login') {
    if (args.includes('--snapshot')) return false
    const hasKey = args.includes('--api-key') && args[args.indexOf('--api-key') + 1] !== '-'
    return !hasKey
  }
  if (cmd === 'api') return args.includes('--api-key') && args[args.indexOf('--api-key') + 1] === '-'
  return false
}

/** Never echo a key back into the transcript. */
export function redact(args: string[]): string {
  return args.map((a, i) => (args[i - 1] === '--api-key' && a !== '-' ? '****' : a)).join(' ')
}

/** What a subcommand is missing, said before anything runs. */
export function missing(args: string[]): string | null {
  const [cmd, tool] = args
  if (cmd === 'login' && (!tool || tool.startsWith('-') || ((!args[2] || args[2].startsWith('-')) && !args.includes('--profile')))) {
    return 'Usage: /llmx login <claude|codex|gemini|agy|opencode|cursor> <profile>'
  }
  if (cmd === 'logout' && (!tool || tool.startsWith('-') || (!args[2] && !args.includes('--profile')))) {
    return 'Usage: /llmx logout <claude|codex|gemini|agy|opencode|cursor> <profile>'
  }
  return null
}
