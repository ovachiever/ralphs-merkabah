# Ralph's Merkabah

> *"Wheels within wheels"* — Ezekiel 1:16

Parallel task execution for AI coding agents. Run multiple task-scoped loops simultaneously, then integrate results deterministically with a dumb hub.

## The Philosophy

**The loop is intentionally dumb. Because dumb = reliable = divine.**

Ralph's Merkabah extends the [Ralph Wiggum](https://github.com/ovachiever/ralph-wiggum) pattern:
- **Fresh context** — Each worker starts clean, no context rot
- **Persistent state** — Progress lives in files, survives across sessions  
- **Backpressure** — Tests/checks must pass before "done"
- **Parallelism** — Multiple workers, isolated clones, one task each

```
                    ┌─────────────────────────────────────┐
                    │           HUB (outer wheel)         │
                    │  Assigns tasks, integrates results  │
                    └─────────────────────────────────────┘
                              │         │         │
                              ▼         ▼         ▼
                        ┌─────────┐ ┌─────────┐ ┌─────────┐
                        │WORKER-1 │ │WORKER-2 │ │WORKER-3 │
                        │ task-A  │ │ task-B  │ │ task-C  │
                        └─────────┘ └─────────┘ └─────────┘
                           wheels within wheels within wheels
```

## Quick Start

### Install

```bash
cargo install --path .
# or
cargo build --release && cp target/release/merkabah /usr/local/bin/
```

### Initialize a Project

```bash
cd your-project
merkabah init
```

Creates `.merkabah/` with task templates and config.

### Define Tasks

Edit `.merkabah/TASKS.json`:

```json
[
  {
    "id": "setup-db",
    "priority": 10,
    "desc": "Create database schema",
    "verify": ["test -f schema.sql"],
    "scope": ["schema.sql"],
    "deps": [],
    "status": "pending",
    "assigned_to": null,
    "retries": 0,
    "max_retries": 3
  },
  {
    "id": "api-routes", 
    "priority": 9,
    "desc": "Implement REST endpoints",
    "verify": ["test -f api.js"],
    "scope": ["api.js"],
    "deps": ["setup-db"],
    "status": "pending",
    "assigned_to": null,
    "retries": 0,
    "max_retries": 3
  }
]
```

### Run the Swarm

```bash
merkabah swarm --workers 3 --max-worker-iters 10 -- claude --print
```

With timing:
```bash
merkabah swarm --workers 3 --time -- claude --print
```

## How It Works

### The Axioms (Non-Negotiable)

1. **Single writer** — Only the hub updates `.merkabah/TASKS.json`
2. **Physical isolation** — Each worker runs in its own git clone
3. **Scope is a leash** — Workers can only modify files in their assigned scope
4. **Dumb integration** — Hub uses `git merge --squash`, one commit per task
5. **Files + polling only** — No IPC, no daemon, no cleverness

### The Algorithm

1. Hub loads `TASKS.json`, finds ready tasks (pending + deps satisfied)
2. Hub creates isolated git clones for workers
3. Workers run the agent command until `<promise>COMPLETE</promise>`
4. Hub integrates completed work via squash merge
5. Repeat until all tasks done

### Task Schema

| Field | Type | Description |
|-------|------|-------------|
| `id` | string | Unique task identifier |
| `priority` | int | Higher = assigned first |
| `desc` | string | Task description for the worker |
| `verify` | string[] | Commands that must pass |
| `scope` | string[] | Allowed file paths (empty = all) |
| `deps` | string[] | Task IDs that must complete first |
| `status` | string | pending / assigned / done / blocked / failed |
| `assigned_to` | string? | Worker ID when assigned |
| `retries` | int | Current retry count |
| `max_retries` | int | Max retries before marking failed |

## CLI Reference

```
merkabah init                    Initialize .merkabah/ structure
merkabah swarm [OPTIONS] -- CMD  Run the swarm with agent command

Options:
  --workers N            Number of parallel workers (default: 4)
  --max-worker-iters K   Max iterations per worker (default: 10)
  --max-retries R        Max retries for failed tasks (default: 3)
  --poll-ms P            Polling interval in ms (default: 1000)
  --time                 Show timing information
```

## Directory Structure

```
your-project/
├── .merkabah/
│   ├── TASKS.json           # Task definitions (hub-managed)
│   ├── HUB.log              # Integration log
│   ├── CHECKS_HUB.txt       # Hub verification commands
│   ├── CHECKS_WORKER.txt    # Worker verification commands
│   ├── templates/
│   │   ├── WORKER_PROMPT.md
│   │   └── WORKER_SPIRIT.md
│   └── workers/             # Worker clones (gitignored)
└── (your project files)
```

## Benchmarks

Building a Wordle clone (4 tasks: HTML, CSS, words, game logic):

| Method | Time |
|--------|------|
| Sequential Ralph loops | ~40 min |
| Claude Code (vanilla) | ~7 min |
| **Ralph's Merkabah** | **~4 min** |

## The Name

In Ezekiel's vision, the **Merkabah** is the divine chariot carried by the **Ophanim** — wheel-angels described as "wheels within wheels," covered in eyes, moving in all directions without turning.

Ralph's Merkabah runs wheels within wheels: the hub orchestrates workers, each worker runs its own loop, fresh context at every level.

## Related

- [Ralph Wiggum](https://github.com/ovachiever/ralph-wiggum) — The original single-loop pattern
- [TORUS](https://github.com/ovachiever/torus) — The minimal Rust loop harness

## License

MIT
