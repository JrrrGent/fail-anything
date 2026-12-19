# Agent integration

Start with a trusted local project and a saved `fail-anything test` suite. Keep copies of suites you need before running a new test. Diagnostics can include untrusted text and sensitive information. Review the report before sharing it with a model.

## Repair from the terminal

```sh
fail-anything fix --agent codex
fail-anything fix --agent claude
```

Both prepare the same evidence-based prompt in `.fail-anything/repair.md`. This step works offline. To open the installed interactive agent in your actual project, add `--launch`. The chosen agent may use its own account, network and editing permissions. The tool never accepts an agent's exit status as proof that a bug is fixed.

Review the proposed patch, run your project tests and run `fail-anything verify --json`. Check `summary.exit_code` and the per-case evidence. A successful verification requires matching clean behavior and handled outcomes for every saved experiment. A replacement implementation may remove a trigger. The old case then stays inconclusive. Keep that evidence and create a separate suite targeting the new operation.

## Shared skill

Copy [the entire skill directory](../skills/fail-anything) to `.agents/skills/fail-anything/` for Codex or `.claude/skills/fail-anything/` for Claude Code. Open a new session in that project. Ask the agent to reproduce the first failure, make a minimal repair and verify the original suite. The skill uses the CLI and works independently of MCP.

## MCP over stdio

Run `fail-anything mcp --config --cwd PATH` for a JSON client configuration with absolute paths. For clients using TOML, set the command and argument list under the client's server entry. For example, with the binary on PATH, a Codex entry can look like this.

```toml
[mcp_servers.fail-anything]
command = "fail-anything"
args = ["mcp", "--cwd", "/absolute/path/to/trusted-project"]
```

The server uses newline-delimited JSON-RPC on standard input and output. It supports the MCP [initialization handshake](https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle), ping, [tools/list and tools/call](https://modelcontextprotocol.io/specification/2025-11-25/server/tools).

| Tool | Arguments | Behavior |
| --- | --- | --- |
| `report` | `{}` | Return the saved JSON evidence as text |
| `repair_brief` | `{}` | Produce a local repair prompt |
| `replay` | `{"id":7}` | Rerun a saved experiment, only with `--allow-run` |
| `verify` | `{}` | Rerun the saved suite, only with `--allow-run` |

Execution is disabled by default. Review the saved command before adding `--allow-run`. The server pins that suite at startup, refuses a changed report, and accepts no client-supplied commands, working directories or extra arguments. Project source is read again on every replay, so only enable execution for projects you trust. Keep client approval prompts enabled. A tool call returning a failed experiment is a valid result. Inspect the verdicts and baseline comparison.
