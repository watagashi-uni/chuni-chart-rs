// SPDX-License-Identifier: AGPL-3.0-only
#[cfg(not(target_arch = "wasm32"))]
mod access_log;
pub mod chart;
#[cfg(not(target_arch = "wasm32"))]
pub mod config;
#[cfg(not(target_arch = "wasm32"))]
mod etag;
pub mod judgement;
pub mod layout;
#[cfg(not(target_arch = "wasm32"))]
mod queue;
pub mod render;
pub mod scroll;
#[cfg(not(target_arch = "wasm32"))]
pub mod service;
#[cfg(not(target_arch = "wasm32"))]
mod storage;
#[cfg(not(target_arch = "wasm32"))]
mod worker_limits;
pub type Result<T> = std::result::Result<T, String>;
pub const MAX_INPUT_BYTES: usize = 20 * 1024 * 1024;
pub const MAX_EVENTS: usize = 24_000;
pub const MAX_OUTPUT_BYTES: usize = 16 * 1024 * 1024;
