/*
   tendabike - the bike maintenance tracker

   Copyright (C) 2023  Christoph Rohland

   This program is free software: you can redistribute it and/or modify
   it under the terms of the GNU Affero General Public License as published
   by the Free Software Foundation, either version 3 of the License, or
   (at your option) any later version.

   This program is distributed in the hope that it will be useful,
   but WITHOUT ANY WARRANTY; without even the implied warranty of
   MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
   GNU Affero General Public License for more details.

   You should have received a copy of the GNU Affero General Public License
   along with this program.  If not, see <https://www.gnu.org/licenses/>.

*/

//! This module defines the types used in the tendabike application.
//!
//! It includes the types for parts and activities, as well as their relationships.
//!
//! The types defined in this module are used throughout the application to ensure type safety and consistency.

use derive_more::{Display, From, Into};
use serde_derive::{Deserialize, Serialize};
use std::str::FromStr;

mod objects;
use crate::TbResult;
use objects::{ACTTYPES, PARTTYPES};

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
    /// The single (unpaired) slot: a part that has no front/rear distinction.
    #[display("single")]
    Single,
}

impl FromStr for Position {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "front" => Ok(Self::Front),
            "rear" => Ok(Self::Rear),
            "single" => Ok(Self::Single),
            _ => Err(format!("unknown position: {s}")),
        }
    }
}

#[derive(
    Clone,
    Copy,
    Debug,
    Display,
    From,
    Into,
    Hash,
    PartialEq,
    PartialOrd,
    Ord,
    Eq,
    Serialize,
    Deserialize,
)]
pub struct PartTypeId(i32);

/// List of all valid part types.
///
/// We distinguish main parts from spares:
/// - Main parts can be used for an activity - like a bike
/// - Spares can be attached to other parts and are subparts of main parts
///
/// Where a part mounts is the pair (`main`, `hooks`): `hooks` are the types
/// of the parts it mounts on directly, `main` the top-level gear type of the
/// assembly it rides in. Attachments store one flat row per part (ADR-0003):
/// `gear` is the top-level part, and the row's `position` (one of the type's
/// declared slots) says where in the assembly the part sits — a brake pad on
/// a bike carries `gear` = the bike and `position` = the pad's side.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct PartType {
    /// The primary key
    pub id: PartTypeId,
    /// The display name
    pub name: String,
    /// The top-level gear type of the assembly this part rides in
    pub main: PartTypeId,
    /// The types of parts this type mounts on directly (its valid mount slots)
    pub hooks: Vec<PartTypeId>,
    /// the order for displaying types
    pub order: i32,
    /// Potential group
    pub group: Option<String>,
    /// The slots this type's parts can occupy: a part's attachment row always
    /// carries one of them. A wheel its side ([front] / [rear]), a tire or
    /// brake rotor both sides, a cassette [rear], every other type [single].
    #[serde(default)]
    pub positions: Vec<Position>,
}

impl PartType {
    pub fn all_ordered() -> Vec<Self> {
        PARTTYPES.values().cloned().collect()
    }
}

#[derive(
    Clone,
    Copy,
    Debug,
    Display,
    From,
    Into,
    Hash,
    PartialEq,
    PartialOrd,
    Ord,
    Eq,
    Serialize,
    Deserialize,
)]
pub struct ActTypeId(i32);

/// The list of activity types
/// Includes the kind of gear which can be used for this activity
/// multiple gears are possible
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActivityType {
    /// The primary key
    pub id: ActTypeId,
    /// The name
    pub name: String,
    /// Gears which can be used for this activity type
    pub gear_type: PartTypeId,
}

impl PartTypeId {
    /// Create a new PartTypeId from an i32 value.
    pub const fn from_id(id: i32) -> Self {
        Self(id)
    }

    /// get the full type for a type_id
    pub(crate) fn get(self) -> TbResult<PartType> {
        PARTTYPES
            .get(&self)
            .cloned()
            .ok_or(crate::Error::NotFound(format!(
                "parttype {self} does not exist"
            )))
    }

    /// Resolve the unique parent of this type at a slot: the single type in
    /// this type's `hooks` that admits the slot — one whose own slot set
    /// contains it, or a single-slot parent, which lets the child choose from
    /// the child's own set. The registry invariant (the (parent, slot) pairs
    /// across a hook list are unique) makes the parent of any row
    /// unambiguous.
    pub fn parent_at(self, position: Position) -> TbResult<PartTypeId> {
        let t = self.get()?;
        let mut found = None;
        for parent in &t.hooks {
            let pt = parent.get()?;
            let admits = pt.positions.contains(&position) || pt.positions == [Position::Single];
            if admits {
                if found.is_some() {
                    return Err(crate::Error::NotFound(format!(
                        "parttype {self} admits slot {position} through two parents"
                    )));
                }
                found = Some(*parent);
            }
        }
        found.ok_or_else(|| {
            crate::Error::NotFound(format!("parttype {self} has no parent at slot {position}"))
        })
    }

    pub(crate) fn is_main(self) -> TbResult<bool> {
        let t = self.get()?;
        Ok(t.hooks.is_empty())
    }

    /// recursively look for subtypes to self in the PartType vector
    fn filter_types(self, types: &mut Vec<PartType>) -> Vec<PartType> {
        // let mut res = types
        //     .drain_filter(|x| x.hooks.contains(&self) || x.id == self)
        //     .collect::<Vec<_>>();
        let mut res = Vec::new();
        let mut i = 0;
        while i < types.len() {
            let x = &types[i];
            if x.hooks.contains(&self) || x.id == self {
                res.push(types.remove(i));
            } else {
                i += 1;
            }
        }

        for t in res.clone().iter() {
            res.append(&mut t.id.filter_types(types));
        }
        res
    }

    /// get all the type_ids you can attach - even indirectly - to this type_id
    pub(crate) fn subtypes(self) -> Vec<PartTypeId> {
        let mut types = PartType::all_ordered();
        self.filter_types(&mut types)
            .into_iter()
            .map(|t| t.id)
            .collect()
    }

    /// Get the activity types valid for this part_type
    pub(crate) fn act_types(&self) -> Vec<ActTypeId> {
        ACTTYPES
            .values()
            .filter(|a| a.gear_type == *self)
            .map(|a| a.id)
            .collect()
    }
}

impl ActivityType {
    pub fn all_ordered() -> Vec<ActivityType> {
        ACTTYPES.values().cloned().collect()
    }
}

#[cfg(test)]
mod types_tests;
