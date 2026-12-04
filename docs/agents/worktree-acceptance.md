# Two-worktree acceptance

Manual diagnostic for changes to fresh dependency preparation or build
isolation that need coverage beyond the native-session, verification, and design
regression tests. Ordinary feature, verification-tool, capture-tool, and
runtime-isolation changes do not require it.

Because this exercise starts with fresh dependencies and build directories, its
runtime includes initial compilation and sits outside the prepared-worktree
five-minute verification target.

## Local run

1. Provision a supported Linux host per
   [host provisioning](../development.md#provision-the-development-host-explicitly)
   with network access for locked downloads, native IPC/sockets, and writable
   `/tmp` and `/var/tmp/roonscape` (or `ROONSCAPE_SCRATCH_DIR`). Do not run
   `npm run setup` or provision Roon Authorization.
2. Create **two clean, distinct Git worktrees** at the candidate revision, each
   without `node_modules`, `target`, or `src/bridge/dist`. The script validates
   these preconditions and never creates/deletes worktrees or switches branches.
3. Run the exercise (needs only Node before preparation):

```sh
npm run accept:worktrees -- /absolute/worktree-a /absolute/worktree-b
```

See [`scripts/accept-worktrees.mjs`](../../scripts/accept-worktrees.mjs) for
the exact sequence: it runs `dev:prepare` in both worktrees, starts an isolated
headless Idle sentinel in A, runs concurrent `npm run verify -- --design` in A
and B, runs concurrent focused `review:presentations:built` captures, cancels
B's review CLI with SIGTERM (asserting exit `130` within 5 seconds and bounded
cleanup while A and the sentinel finish undisturbed), and verifies resource
removal.

## Outcomes and diagnostics

- **Success**: exits `0` and removes scratch diagnostics and captures; build
  products stay in each worktree. The intentional cancellation of B counts as
  success for the exercise while remaining `cancelled` in B's capture progress
  file.
- **Failure**: exits nonzero and leaves an `acceptance.*` directory under
  `/var/tmp/roonscape` (or `ROONSCAPE_SCRATCH_DIR`), plus any failed
  verification's `review.*` directory.
- **Budget**: a shared 30-minute work budget covers preparation, builds,
  verification, and captures (CI grants 35 minutes for the step inside its
  45-minute job limit). Expiry triggers bounded cleanup outside the work budget.
  These are hang watchdogs, not performance targets; the 5-second cancellation
  check remains behavioral.

## Ubuntu CI

Run the **CI** workflow manually on a published candidate ref with
`two_worktrees=true` (CI creates the two detached worktrees on Ubuntu 26.04 and
uploads failure diagnostics for seven days):

```sh
gh workflow run ci.yml --ref <published-candidate-ref> -f two_worktrees=true
gh run view <run-id> --log
gh run download <run-id> --name verification-<run-id>-<attempt> --dir <destination>
```

Dispatching workflows or publishing refs requires explicit session permission.
A local pass does not substitute for an Ubuntu CI run.
