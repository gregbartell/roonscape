# Issue tracker: GitHub

Issues and specs for this repository live as GitHub issues. Use the `gh` CLI for
all operations.

## Conventions

- **Create an issue**: `gh issue create --title "..." --body-file <file>` (or
  `--body "..."` for short single-line text). Write multi-line bodies to a file
  and pass `--body-file` to preserve formatting.
- **Read an issue**: `gh issue view <number> --json number,title,body,labels,comments`
  for structured/jq access, or `gh issue view <number> --comments` for plain
  text.
- **List issues**: `gh issue list --state open --json number,title,body,labels,comments --jq '[.[] | {number, title, body, labels: [.labels[].name], comments: [.comments[].body]}]'`
  with appropriate `--label` and `--state` filters.
- **Sub-issues**: `gh issue create --parent <parent> ...`, or
  `gh issue edit <parent> --add-sub-issue <child>` (`gh` 2.94+). On older `gh`,
  use `gh api --method POST repos/<owner>/<repo>/issues/<parent>/sub_issues -F sub_issue_id=<child-db-id>`
  or fall back to `Part of #<parent>` in the child body.
- **Blocking dependencies**: `gh issue create --blocked-by <n>,<n> ...` or
  `gh issue edit <child> --add-blocked-by <blocker>` (`gh` 2.94+). On older
  `gh`, use `gh api --method POST repos/<owner>/<repo>/issues/<child>/dependencies/blocked_by -F issue_id=<blocker-db-id>`
  where `<blocker-db-id>` is `gh api repos/<owner>/<repo>/issues/<n> --jq .id`
  (not `#number` or `node_id`), or fall back to `Blocked by: #<n>` in the body.
- **Count open blockers**: `gh api repos/<owner>/<repo>/issues/<n> --jq .issue_dependencies_summary.blocked_by`
  (`0` means startable).
- **Comment on an issue**: `gh issue comment <number> --body-file <file>` (or
  `--body "..."` for short text).
- **Apply / remove labels**: `gh issue edit <number> --add-label "..."` /
  `--remove-label "..."`.
- **Close**: post any explanation with `gh issue comment <number> --body-file <file>`,
  then run `gh issue close <number>` (on an already-closed issue,
  `gh issue close --comment` drops the comment and still exits `0`).

`gh` infers the repository from `git remote -v` inside a clone. In a fork,
confirm the target with `gh repo view --json nameWithOwner` before the first
`gh issue create` of a session.

## Triage labels

Canonical triage roles map 1:1 to GitHub labels:

| Canonical role    | GitHub label      | Meaning                                  |
| ----------------- | ----------------- | ---------------------------------------- |
| `needs-triage`    | `needs-triage`    | Maintainer needs to evaluate this issue  |
| `needs-info`      | `needs-info`      | Waiting on reporter for more information |
| `ready-for-agent` | `ready-for-agent` | Fully specified, ready for an AFK agent  |
| `ready-for-human` | `ready-for-human` | Requires human implementation            |
| `wontfix`         | `wontfix`         | Will not be actioned                     |

## Pull requests as a triage surface

**PRs as a request surface: no.** Triage discovery covers issues only. For an
explicitly requested PR review, read
`gh pr view <number> --json number,title,body,comments,reviews` and
`gh pr diff <number>`.

GitHub shares one number space across issues and PRs, so resolve a bare `#42`
with `gh pr view 42` and fall back to `gh issue view 42`.

## Skill shorthands

- **"publish to the issue tracker"**: create a GitHub issue.
- **"fetch the relevant ticket"**: read it as in **Read an issue** above.
