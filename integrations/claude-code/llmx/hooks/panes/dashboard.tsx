// /llmx dash: one block per account / API key, one line per model.

import type { On } from 'claude-code'

import type { Group } from '../../types'
import { refresh } from '../lib/cli'
import { ago, bar, clock, human, lpad, meterTone, pad, pct, statusText, tone } from '../lib/format'
import { DASH, patchView, readView, WINDOWS } from '../lib/state'

export function registerDashboard(on: On) {
  on('ui.render', { component: 'Pane', requestId: DASH }, async ($, e) => {
    const { Box, Text, Button } = $.ui.resolve(e)
    const v = await readView($)
    const cols = Math.max(40, e.props.bodyColumns ?? 100)
    const modelW = Math.max(14, Math.min(36, cols - 58))
    const s = v.stats

    const tabs = WINDOWS.map((w, i) => (
      <Button
        key={`w-${w}`}
        hotkey={String(i + 1)}
        variant={w === v.window ? 'primary' : 'secondary'}
        onPress={async () => {
          await patchView($, { window: w })
          await refresh($)
        }}
      >
        {w}
      </Button>
    ))

    const header = (g: Group) => (
      <Text>
        <Text color={tone(g)}>● </Text>
        <Text bold>
          {g.provider} · {g.account}
        </Text>
        {g.active ? <Text color="suggestion">  active</Text> : ''}
        {g.status !== 'ok' ? <Text color={tone(g)}>  {statusText(g)}</Text> : ''}
      </Text>
    )

    const columns = (
      <Text dimColor>
        {'    '}
        {pad('model', modelW)} {lpad('req', 6)} {lpad('input', 8)} {lpad('output', 8)} {lpad('cache r', 8)} {lpad('cache w', 8)}{' '}
        {lpad('last', 5)}
      </Text>
    )

    return (
      <Box flexDirection="column">
        <Box flexDirection="row" gap={1}>
          {tabs}
        </Box>
        {v.error ? <Text color="error">llmx: {v.error}</Text> : ''}
        {s ? (
          <Text dimColor>
            {s.totals.requests} req · in {human(s.totals.input)} · out {human(s.totals.output)} · cache {human(s.totals.cache_read)}/
            {human(s.totals.cache_write)}
          </Text>
        ) : (
          ''
        )}
        {s && s.groups.length === 0 ? <Text dimColor>No accounts or usage yet: /llmx login claude --profile &lt;name&gt;</Text> : ''}
        {(s?.groups ?? []).map(g => (
          <Box flexDirection="column" marginTop={1}>
            {header(g)}
            {g.meters.map(m => (
              <Text>
                {'    '}
                {pad(m.name, 10)} <Text color={meterTone(m.used)}>{bar(m.used, 20)}</Text> {lpad(pct(m.used), 4)}
                <Text dimColor>{m.reset ? `  resets ${clock(m.reset)}` : ''}</Text>
              </Text>
            ))}
            <Box overflowX="scroll" flexDirection="column">
              {g.rows.length === 0 ? <Text dimColor>    no requests in this window</Text> : columns}
              {g.rows.map(r => (
                <Text tabular>
                  {'    '}
                  {pad(r.model, modelW)} {lpad(String(r.requests), 6)} {lpad(human(r.input), 8)} {lpad(human(r.output), 8)}{' '}
                  {lpad(human(r.cache_read), 8)} {lpad(human(r.cache_write), 8)} {lpad(ago(r.last_used), 5)}
                  {r.errors > 0 ? <Text color="error">  {r.errors} err</Text> : ''}
                </Text>
              ))}
            </Box>
          </Box>
        ))}
        <Box marginTop={1}>
          <Text dimColor>Esc close · 1-5 window · refreshes every 4s</Text>
        </Box>
      </Box>
    )
  })
}
