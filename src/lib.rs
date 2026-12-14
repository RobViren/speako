//! Kokoro-82M text to speech on the CPU for x86-64 with AVX2, FMA and F16C, with a user pronunciation rules file
//! and a log of the G2P's judgment calls. The SIMD layer keeps its NEON path, but the model is x86-64 only.

// Kernels index several arrays per loop and take many raw arguments on purpose.
#![allow(clippy::needless_range_loop, clippy::too_many_arguments, clippy::missing_safety_doc)]

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
compile_error!("speako supports only x86_64 and aarch64");

pub mod config;
pub mod log;
pub mod pool;
pub mod rules;
#[cfg(feature = "download")]
mod sha256;
#[allow(dead_code)]
mod simd;
#[cfg(target_arch = "x86_64")]
pub mod tts;
pub mod weights;

pub use config::Config;
pub use pool::Pool;
#[cfg(target_arch = "x86_64")]
pub use tts::{SAMPLE_RATE, Tts, Voice, Word};
pub use weights::Weights;

pub(crate) fn bad(msg: impl Into<String>) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, msg.into())
}
