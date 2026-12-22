//! APHELION communication model.
//!
//! - [`frame`]: frame format and encoder,
//! - [`decoder`]: streaming decoder with resynchronisation after corruption,
//! - [`link`]: seeded unreliable link model (delay, jitter, loss, duplication,
//!   corruption, outage windows, bounded in-flight capacity).
//!
//! This is a model of a space link, not a network stack. See ADR 0006.

pub mod decoder;
pub mod frame;
pub mod link;

pub use decoder::{FrameDecoder, FrameStats};
pub use frame::{MAX_FRAME_PAYLOAD, SYNC, encode_frame};
pub use link::{LinkConfig, LinkStats, SendOutcome, SimulatedLink};
