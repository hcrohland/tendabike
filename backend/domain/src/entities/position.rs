//! The `Position` type: the front/rear place a part occupies in the assembly.
//!
//! A position is a property of the mounting (the `Attachment`), not of the
//! part: a part can be re-mounted at a different position. The type registry
//! declares, per type, which positions its parts can occupy
//! (`PartType::positions`); a type with a non-empty set is a *positioned*
//! type, and its attachments carry one of the declared positions.

use derive_more::Display;
use serde_derive::{Deserialize, Serialize};
use std::str::FromStr;

/// The front/rear place a part occupies in the assembly.
///
/// Recorded on the attachment — the mounting — not on the part: a part can be
/// re-mounted at a different position. The wire form is the lowercase word
/// (`"front"` / `"rear"`), the same word the client's position strings use.
#[derive(
    Clone, Copy, Debug, Display, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Position {
    /// The front of the bike.
    #[display("front")]
    Front,
    /// The rear of the bike.
    #[display("rear")]
    Rear,
}

impl FromStr for Position {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "front" => Ok(Self::Front),
            "rear" => Ok(Self::Rear),
            _ => Err(format!("unknown position: {s}")),
        }
    }
}
