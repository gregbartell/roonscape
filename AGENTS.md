# RoonScape

## Domain docs

Single-context repository: read [`GLOSSARY.md`](GLOSSARY.md) (there is no
`GLOSSARY-MAP.md`) and relevant decisions in [`docs/adr/`](docs/adr/). Use the
glossary's canonical terms in code, tests, docs, and explanations, and surface
conflicts with existing ADRs explicitly. When actively resolving vocabulary gaps
or recording domain decisions, use `domain-modeling`; create or edit domain docs
only when resolved terms or decisions exist.

## Issue tracker and triage

When creating, reading, or triaging GitHub issues or PRs, read
[`docs/agents/issue-tracker.md`](docs/agents/issue-tracker.md) for `gh`
conventions, PR triage scope, and canonical triage labels.

## Worktree setup

Before preparing a worktree, running `dev:prepare`/`dev:diagnose`, or
diagnosing missing tools, fonts, or sandbox execution failures, read
[`docs/agents/worktree-setup.md`](docs/agents/worktree-setup.md).

## Verification

Before choosing focused checks, running final verification, or finishing
performance-affecting Renderer work, read
[Choose checks](docs/agents/verification.md#choose-checks). Follow its pointers
to execution, presentation review, resource comparison, or physical acceptance
only when applicable to the task.

## Durable repository content

Keep committed code, tests, and documentation focused on the current product.
Do not commit completed implementation specs, disposable prototypes, one-off
verification narratives, or historical benchmark results. Never commit
references to personal or development hosts; use reserved example hostnames and
addresses in examples and tests. Preserve protocol knowledge with explicit
confidence levels and limits rather than collection chronology.

RoonScape has no backwards-compatibility requirement. Maintain only the current
configuration contract; do not add legacy accommodations, migration-only
behavior, or tests for obsolete options or configurations.
