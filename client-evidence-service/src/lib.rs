// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Agent-IX

//! Client-owned cloud evidence storage and authenticated views, consuming the
//! Engineering Assurance record and sink contracts.

#![forbid(unsafe_code)]

mod cloud_objects;
pub mod destination;
pub mod identity;
pub mod private_store;
pub mod publisher;
pub mod view;
