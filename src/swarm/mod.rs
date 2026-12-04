//! Native Swarm Engine (`v0.50`):
//! - Atomic `0600` board/member/plan/capture storage (`board.rs`)
//! - Channel & `@mention` router with code-span stripping (`channels.rs`)
//! - Real OS-thread `SwarmScheduler` & Condvar `swarm_wait` (`scheduler.rs`)
//! - Workspace isolation (`inherit` / `share` / `branch`) (`workspace.rs`)
//! - Deterministic 3-minute stall monitor & cold verifier (`monitor.rs`)
//! - HTTP/SSE API routes (`routes.rs`)

pub mod board;
pub mod channels;
pub mod monitor;
pub mod routes;
pub mod scheduler;
pub mod workspace;

pub use routes::{dispatch_swarm_route, try_route_swarm, SwarmRouteRequest, SwarmRouteResponse};
pub use scheduler::{execute_swarm_tool, execute_swarm_tool_with_events};
