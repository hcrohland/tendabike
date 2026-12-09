# Issue tracker: polling fallback (GitHub)

Polling commands for waiting on PR activity when `gh event listen` is unavailable — the preview is github.com-only and needs an account with event subscriptions enabled. If the listener errors on start, wait with these instead. See **Waiting on events** in `docs/agents/issue-tracker.md`.

## Waiting for CI

- `gh pr checks <n> --watch --interval 30 --fail-fast` — blocks until the registered checks finish.
- **Gotcha**: right after a push, no run may exist yet — `gh pr checks --watch` then exits immediately with "no checks reported". Wait until a run exists for the head SHA, then watch. Beyond that, `gh pr checks --watch` exits as soon as the checks that are *registered* pass — before the main CI jobs start, only CodeQL is listed, so it can report green early. Use it to block, then confirm a run exists for the head SHA before acting on the result: `gh run list --branch <head-branch> --limit 1`. Applies both when waiting between commits and before merging.

## Waiting for a review

- Take the count of submitted reviews, then poll until it grows: `gh api repos/<owner>/<repo>/pulls/<n>/reviews --jq '[.[] | select(.submitted_at != null)] | length'`. When it grows, read the new review and its inline comments.
