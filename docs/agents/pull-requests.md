# Pull requests: GitHub

The PR lifecycle for this repo — create, check, merge, review, and waiting on PR activity — via the `gh` CLI. `gh` infers the repo from the git remote; no `owner`/`repo` params needed. Issue-side concerns (labels, dependencies, wayfinding, how tickets close) live in [`issue-tracker.md`](issue-tracker.md).

## Conventions

- **Creating a PR**: write the body with the `pr` skill (there is no PR template in the repo).
- **Sync**: merge `main` into the feature branch (`git merge origin/main`); the `.githooks/pre-push` hook rejects force-pushes (non-fast-forward).

## Common operations

| Operation | Command |
|---|---|
| Create PR | `gh pr create --head <branch> --title "…" --body-file /tmp/body.md` |
| Check PR | sync to current `main`, then verify CI + mergeability — see **Check PR** below |
| Merge PR | **Check PR** (above), then `gh pr merge <n> --squash` |
| PR inline review comments | Fetch and reply — see **Review comments** below |

**Check PR:** verify a PR on a current branch, in order:
1. **Sync** to current `main` (see the **Sync** convention) — `git fetch origin`; only if behind (`git rev-list --count HEAD..origin/main` > 0), `git merge origin/main`, resolve any conflict (see the `resolving-merge-conflicts` skill), then `git push`.
2. **CI:** wait for green via events (see **Waiting on events** below).
3. **Mergeable:** `gh pr view <n> --json mergeStateStatus` reports `CLEAN` — not `BEHIND`, `DIRTY`, or `BLOCKED`. `mergeable: MERGEABLE` alone is not enough: it can read `MERGEABLE` while the branch is `BEHIND` or `BLOCKED`. `BLOCKED` with green checks and an approval usually means unresolved review threads: a reply does not resolve one, and a thread on a file later deleted stays unresolved. Find them via GraphQL `pullRequest.reviewThreads` (`isResolved`); resolve with the `resolveReviewThread` mutation.

**Failure logs:** Get the run ID first (`gh run list --branch <b> --limit 1 --json databaseId --jq '.[0].databaseId'`), then `gh run view <id> --log-failed`. Don't chain the ID extraction into the view command.

**Review comments:** `gh pr view --json comments` returns only the review body, not the inline review comments. Fetch them with `gh api repos/<owner>/<repo>/pulls/<n>/comments` (`--jq '.[] | {id, path, line, original_line, diff_hunk, body}'`); an anchor may be file-level (`line: null`) or pinned to a stale line — compare `original_line`/`diff_hunk` against the current file before editing. When replying, `-F in_reply_to=<id>` sends the id as a number — `-f` stringifies it and the API 422s.

## Waiting on events

`gh event listen --resource <pr-url> --event <type>` blocks until the event fires on the PR — push, not polling. Each event is a thin JSON object whose `data.api_url` points at the changed object — fetch it with `gh api` to learn what changed. Events that happen before the listener attaches are not replayed: read the resource once per listen for anything that landed earlier. Events fire for your own actions too: a review reply re-fires `review.submitted` (check the review's `user`), and marking a PR ready fires `state.changed` — check the actor before acting. The listener exits on the first event: after any state-changing action of your own, expect to relaunch it. Stream drops (`Event stream failed, reconnecting`) are normal; the listener recovers on its own. The preview is github.com-only and needs an account with event subscriptions enabled; if the command errors on start, poll instead — see **Polling fallback** below.

Event types — pass several comma-separated to listen for all of them:

- `com.github.pull_request.check_suite.status.changed.v1` — a check suite on the head commit completed. To wait for CI: after each event read `gh pr checks` — a PR has several check suites and each fires its own event — and move on only when every suite on the head commit is green; confirm a run exists for the head SHA before trusting green (`gh run list --branch <head-branch> --limit 1`), as CI may not have registered every suite yet.
- `com.github.pull_request.review.submitted.v1` — a review was submitted. The event names the review; fetch it with `gh api` to see its state (`APPROVED` / `CHANGES_REQUESTED` / `COMMENTED`) and read its inline comments.
- `com.github.pull_request.state.changed.v1` — the PR changed state — merged, closed, reopened, marked ready for review, or converted to draft. Fetch the PR to see which transition happened.
- `com.github.pull_request.head.changed.v1` — the head branch changed, e.g. after a push. It fires on any push, including your own.
- `com.github.pull_request.merge_conflict.v1` — the PR has a merge conflict. The closest signal for a branch falling behind main, but it fires only on a real conflict — behind without a conflict is silent, so staying in sync stays a git check.

## Polling fallback

Polling commands for waiting on PR activity when `gh event listen` is unavailable.

### Waiting for CI

- `gh pr checks <n> --watch --interval 30 --fail-fast` — blocks until the registered checks finish.
- **Gotcha**: right after a push, no run may exist yet — `gh pr checks --watch` then exits immediately with "no checks reported". Wait until a run exists for the head SHA, then watch. Beyond that, `gh pr checks --watch` exits as soon as the checks that are *registered* pass — before the main CI jobs start, only CodeQL is listed, so it can report green early. Use it to block, then confirm a run exists for the head SHA before acting on the result: `gh run list --branch <head-branch> --limit 1`. Applies both when waiting between commits and before merging.

### Waiting for a review

- Take the count of submitted reviews, then poll until it grows: `gh api repos/<owner>/<repo>/pulls/<n>/reviews --jq '[.[] | select(.submitted_at != null)] | length'`. When it grows, read the new review and its inline comments.