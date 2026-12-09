//! The registry suite: the `ProviderService` forwards at the delivery seam
//! (spec #1131). The gear-import forward is the pin the onboarding spec asks
//! of the first forward that rides the delivery machinery: the op runs in
//! the transaction the registry owns, the transaction commits, and the op's
//! `Summary` routes through the core — the imported parts arrive on the
//! user's personal SSE stream as upsert entries of the frame (the route
//! answers `204`; the dialog's chips derive from the parts state, not from
//! a response body).
//!
//! The executor drives the provider's direct ops through the `ProviderOps`
//! seam (the `DomainFacade` precedent, which lives in the provider layer):
//! the suite mocks the provider functions — never the provider crate's store
//! types. The op's internals
//! (the guards, the in-transaction provider resolve, the gear import over
//! the provider HTTP) are the provider layer's concern, verified against
//! the provider store doubles in `tb_provider`'s dispatch suite.

use std::sync::Arc;
use std::time::Duration;

use tb_provider::MockProviderOps;
use tb_provider::ProviderService;

use super::ExecutorStatus;
use super::Registry;
use crate::MockDomainFacade;
use crate::executor::executor_tests::{FakeSource, MockConn, MockLane, part_owned_by};
use crate::facade::{PartId, Summary, TbResult, UserId, mock_session};

/// The registry's gear-import forward (spec #1131): the provider op runs in
/// the registry's transaction (the ops seam serves the canned `Summary` the
/// op would return — the imported parts), the transaction commits, and the
/// parts ride the user's personal SSE stream as upsert entries of the frame
/// — the route answers `204`, so the frame is the only delivery surface the
/// dialog's chips see.
#[tokio::test]
async fn onboard_gear_delivers_the_imported_parts_on_the_user_stream() -> TbResult<()> {
    let user_id = UserId::from(9);
    // The provider-op seam: the gear import is canned — the op's `Summary`
    // carries the imported parts (the op's internals are the provider
    // layer's concern).
    let part = part_owned_by(user_id);
    let mut canned = Summary::default();
    canned.parts.upsert(part.clone());
    let mut ops = MockProviderOps::<MockConn>::new();
    ops.expect_onboard_gear()
        .withf(move |uid, _store| *uid == user_id)
        .times(1)
        .returning(move |_uid, _store| {
            let canned = canned.clone();
            Box::pin(async move { Ok(canned) })
        });
    // The transaction the forward owns: `begin` hands out the connection the
    // op works against (canned), `commit` closes it.
    let mut conn = MockConn::new();
    conn.expect_commit().returning(|| Ok(()));
    let registry = Registry::new(
        FakeSource::with(conn),
        MockDomainFacade::<MockConn>::new(),
        MockLane::new(),
        Arc::new(ops),
        Duration::from_secs(60),
    );
    // The synthetic running executor stands in for the rider's live loop:
    // its frame channel is the user's SSE stream the frame must reach.
    let mut frames = registry
        .install_executor_for_test(user_id, ExecutorStatus::Running)
        .await;

    let summary = registry
        .onboard_gear(Box::new(mock_session(user_id)))
        .await?;

    // The frame: the imported part, upserted under its id, on the user's
    // personal stream (the session is personal — no shop, so the delivery
    // context routes the single push to the acting user).
    let frame = frames
        .try_recv()
        .expect("the gear-import frame rides the user's stream");
    assert_eq!(frame.parts.len(), 1, "one part rides the frame");
    assert_eq!(
        frame.parts.get(&PartId::from(1)),
        Some(&part),
        "the frame carries the imported part as an upsert entry"
    );
    // The forward answers the same Summary it delivered.
    assert_eq!(summary, frame, "the reply is the delivered frame");
    Ok(())
}
