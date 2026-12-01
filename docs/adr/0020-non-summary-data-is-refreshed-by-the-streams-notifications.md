# Non-Summary data is refreshed in response to the stream's notifications

**Status:** Accepted.

The client's single path into entity state is the `Summary` over stream frames. Some data the views need is deliberately *not* in the `Summary`: a `ShopSubscription` (a per-user / shop-scoped relationship, not a per-user entity) and a shop's parts count (a shop's parts are owned by their subscribers, so the owner's personal `Summary` cannot carry them). We decided those views **re-fetch over HTTP, and the re-fetch is triggered by the stream** — specifically by the notification the change produces (every such change produces a notification that rides the stream to the right recipient). A general frame-listener in the client data layer lets a view register "when a frame carries a notification of kind *X*, re-fetch my data." The ad-hoc `window`-event bus that papered over this gap is removed.

## Considered options

- **Push the data into the `Summary`.** Rejected: a `ShopSubscription` is a per-user / shop-scoped relationship, not a per-user entity, and a shop's parts are owned by subscribers — neither fits the per-user `Summary`, and forcing them in would only half-work (the shop-scoped views still could not be per-user). It would fight the domain model the backend already settled.
- **The ad-hoc `window`-event bus (status quo).** Rejected: it is a second, non-stream notification channel that duplicates what the stream already provides, and it is fragile — it shipped with a dead listener (`shop-updated`, listened to, never dispatched).
- **Keep the manual fetch with no trigger.** Rejected: the views go stale.

## Consequences

- The client gains one general seam — a frame-listener — at the highest point the trigger logic can be tested; a shared door helper (filter by notification kind, debounce a burst, pass the frame for shop-scoping) is built on it.
- A view that depends on non-`Summary` data has a brief gap: the notification lands before the re-fetch completes, so a derived display (the notification panel's approved/rejected text) degrades to a generic form for a moment.
- The invariant the design relies on: **every mutation of this data produces a notification.** A change that produced no notification would not trigger a refresh. The domain already holds this for the subscription lifecycle and part registration; a new mutation of non-`Summary` data must keep it.
- **Test frame shape must match the delivery mode.** A component test for a shop-scoped view that is reachable in personal mode (notification-only frames, empty `shops` map) must feed a notification-only frame, not a full frame. Feeding a full frame masks the guard's behaviour in personal mode: the test passes because the shop is in `frame.shops`, while production never puts it there. See [`backend/docs/exec.md`](../../backend/docs/exec.md) § Frame shapes.
