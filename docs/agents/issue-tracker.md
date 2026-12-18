# Issue tracker: GitHub

Issues and specs for this repo live as GitHub issues. Use the `gh` CLI for all operations. `gh` infers the repo from the git remote; no `owner`/`repo` params needed.

## Conventions

- **Feature label**: one `feature:<slug>` label per feature.
- **Non-feature issues** (bugs, flaky tests, chores): apply the triage label only — no `feature:` label.
- **Labels are additive/removal**: `gh issue edit --add-label` / `--remove-label` modify the set; `--label` replaces it entirely.
- **Labels must exist before use**: create with `gh label create <name> --color <hex>` (bare hex like `0366d6`, not a UI color name).
- **Sub-issues and dependencies** use issue numbers (`#N`), not database ids.
- **Close from a PR**: a squash merge **collects each commit's `Closes #N` line** into the squashed commit, so each ticket closes via the `Closes #N` in its **own commit** (one issue per line — a line with several space-separated numbers closes only the first). The PR body carries `Closes` for the **umbrella spec only**. Take the collection as a given: just merge and GitHub assembles the squash commit (title + PR body + each commit's `Closes` line) — no verifying, no custom squash commit message.

The PR lifecycle — create, check, merge, review, and waiting on PR activity — lives in [`docs/agents/pull-requests.md`](pull-requests.md).

## Common operations

| Operation | Command |
|---|---|
| List open issues | `gh issue list --state open --json number,title,assignees,labels` |
| View an issue | `gh issue view <n> --json title,body,labels,assignees,state,comments,subIssues` |
| Create an issue | `gh issue create --title "…" --body-file /tmp/body.md --label "…"` |
| Create as sub-issue | `gh issue create --title "…" --body-file /tmp/body.md --parent <n>` |
| Create blocked by | `gh issue create --title "…" --body-file /tmp/body.md --blocked-by <n1>,<n2>` |
| Edit labels | `gh issue edit <n> --add-label "…" --remove-label "…"` |
| Assign | `gh issue edit <n> --add-assignee <login>` |
| Comment | `gh issue comment <n> --body-file /tmp/body.md` |
| Close | `gh issue close <n> --reason completed` |
| Add sub-issue | `gh issue edit <parent> --add-sub-issue <child1>,<child2>` |
| Add blocked-by | `gh issue edit <n> --add-blocked-by <blocker1>,<blocker2>` |
| Add blocking | `gh issue edit <n> --add-blocking <n1>,<n2>` |
| Check blockers | `gh issue view <n> --json blockedBy` |

**Body gotcha:** a markdown body with backticks (or other shell-special characters) passed inline to `--body` trips the shell's command-substitution scanner. Write the body to a temp file and pass `--body-file` instead — the create/comment rows above do.

**Hint noise:** gh may append an extension `hint:` block (about waiting for review or merge) after command output. When consuming output programmatically, filter it: `gh ... 2>&1 | sed '/^hint:/,$d'`.

## Pull requests as a triage surface

**PRs as a request surface: no.** _(Set to `yes` if this repo treats external PRs as feature requests; `/triage` reads this flag.)_

GitHub shares one number space across issues and PRs, so a bare `#42` may be either: try `gh pr view 42` and fall back to `gh issue view 42`.

## When a skill says "publish to the issue tracker"

The **Create an issue** command above.

## When a skill says "fetch the relevant ticket"

The **View an issue** command above.

## Wayfinding operations

Used by `/wayfinder`. The **map** is a single issue with **child** issues as tickets.

- **Map**: a single issue labelled `wayfinder:map`, holding the Notes / Decisions-so-far / Fog body.
- **Child ticket**: an issue linked to the map as a GitHub sub-issue. Labels: `wayfinder:<type>` (`research`/`prototype`/`grilling`/`task`). Once claimed, the ticket is assigned to the driving dev.
- **Blocking**: GitHub's native issue dependencies (UI-visible) — the **Add blocked-by** command above. A ticket is unblocked when every blocker is closed.
- **Frontier query**: list open issues with `wayfinder:` labels (excluding `wayfinder:map`), filter to unassigned, then check `blockedBy` on the candidates. First in number order wins.
  ```bash
  gh issue list --state open --json number,title,assignees,labels,blockedBy \
    | jq '[.[] | select(.labels | any(.name | startswith("wayfinder:") and . != "wayfinder:map")) | select((.assignees | length) == 0) | select(.blockedBy.nodes | all(.state == "CLOSED"))]'
  ```
- **Claim**: the **Assign** command above with `<login>` set to `@me` — the session's first write.
- **Resolve**: **Comment** → **Close** (commands above) → append to the map's Decisions-so-far in a single shell call: `gh issue view <map> --json body --jq .body > /tmp/map.md && sed -i '/^## Not yet specified/i\
- [<title>](<link>): <gist>' /tmp/map.md && gh issue edit <map> --body-file /tmp/map.md`.
