//! Pinned owner authority and cumulative signed rosters. Unsigned snapshot or
//! content metadata cannot grant membership once this boundary is installed.

use super::Store;
use crate::sync::{
    crypto::DeviceIdentity,
    membership::{MembershipRoster, RosterAnchor, RosterMember, SignedRoster, same_identity},
    pairing::{ApprovedPair, PairingDevice},
};
use anyhow::{Context, Result, ensure};
use rusqlite::{OptionalExtension, params};

mod authority;
mod members;

#[cfg(test)]
mod tests;
