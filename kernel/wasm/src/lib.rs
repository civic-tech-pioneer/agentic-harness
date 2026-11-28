//! The agent kernel as a watane mod (TECHNICAL 1, 2.1, 2.3): the exports of `wit/world.wit` over
//! the `agent-kernel` crate, whose `Host` and `State` this crate implements over host 19's imports.
//!
//! `map` holds the host-independent mappings and is tested natively; `component` is the glue.
//! The feature `agent-access` builds world `agent-f` of `wit-pending/`: `agent` with watane
//! F-P2's `agent-access`, `caller.connection` and the `offers` collect (TECHNICAL 15, S170).

#[cfg(not(feature = "agent-access"))]
wit_bindgen::generate!({
    world: "agent",
    path: "wit",
    generate_all,
});

#[cfg(feature = "agent-access")]
wit_bindgen::generate!({
    world: "agent-f",
    path: "wit-pending",
    generate_all,
});

pub mod map;

#[cfg(target_arch = "wasm32")]
mod component;
