# llmx for Claude Code

One command, `/llmx`, backed by the `llmx` CLI (the same words work in a terminal):

- `/llmx sw` opens a picker of your Claude accounts; `/llmx sw <profile>` or `/llmx sw next` switches right away, mid-session, no restart. Auto-switch when an account reaches its limit stays on.
- `/llmx dash [5h|1d|7d|30d|all]` shows usage per account and API key, one line per model (requests, input, output, cache). Esc closes it.
- `/llmx login <claude|codex|gemini|agy|opencode|cursor> --profile <name>` signs a profile in with the tool's official login (an existing profile is signed in again).
- `/llmx logout <tool> <profile>` removes a profile.
- `/llmx api <preset> --api-key <key>` or `/llmx api --endpoint <url> --provider <name> --api-key <key>` adds an API key (`--api-key -` asks for it hidden).

Install with `llmx setup`, which also starts the background proxy.
