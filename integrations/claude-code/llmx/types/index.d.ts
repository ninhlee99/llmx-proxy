export type Meter = { name: string; used: number; reset: number | null; source: string }

export type ModelRow = {
  provider: string
  account: string
  model: string
  requests: number
  errors: number
  input: number
  output: number
  cache_read: number
  cache_write: number
  last_used: number
}

export type Group = {
  provider: string
  kind: string
  account: string
  subscription: boolean
  active: boolean
  status: 'ok' | 'near' | 'cooldown'
  cooldown_until: number | null
  reason: string | null
  meters: Meter[]
  totals: { requests: number; input: number; output: number; cache_read: number; cache_write: number }
  rows: ModelRow[]
}

export type Stats = {
  window: string
  generated_at: number
  totals: { requests: number; errors: number; input: number; output: number; cache_read: number; cache_write: number }
  groups: Group[]
}

export type View = { stats: Stats | null; error: string | null; window: string }

declare module 'claude-code' {
  interface PluginState {
    llmx: { view: Shaped<View> }
  }
}
