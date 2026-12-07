# mcpax — Agent MCP Bridge

Use `mcpax` via shell instead of loading raw MCP schemas.

## Commands
- `mcpax` — list configured servers and cached tool counts
- `mcpax sync` — refresh registry from IDE configs (read-only)
- `mcpax search <query>` — find tools offline
- `mcpax schema <server.tool>` — inspect TypeScript signature
- `mcpax call <server.tool> [k=v... | --stdin | --file <path>]` — call one tool
- `mcpax batch --stdin` — run `[{"tool":"s.t","args":{...}}]` concurrently
- `mcpax expand <ref>` — drill into cached full output offline

## Output Shaping Flags (`call`, `batch`, `expand`)
`--select a,b.c` `--where k=v|k!=v|k~v` `--limit N` `--grep pat` `--full`
