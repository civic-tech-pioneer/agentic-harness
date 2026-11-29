//! The agent kernel as a watane mod (TECHNICAL 1, 2.1, 2.3): the exports of `wit/world.wit` over
//! the `agent-kernel` crate, whose `Host` and `State` this crate implements over host 19's imports.
//!
//! `map` holds the host-independent mappings and is tested natively; `component` is the glue.
//! World `agent` imports watane F-P2's `agent-access`, `caller.connection` and the `offers`
//! collect (TECHNICAL 15, S170).

wit_bindgen::generate!({
    world: "agent",
    path: "wit",
    generate_all,
});

pub mod map;

#[cfg(target_arch = "wasm32")]
mod component;
