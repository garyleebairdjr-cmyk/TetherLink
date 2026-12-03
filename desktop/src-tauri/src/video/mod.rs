//! Video calls between Tether Link installs. See docs/VIDEO_DESIGN.md.
#[cfg(target_os = "linux")]
pub mod rtc;
#[cfg(target_os = "linux")]
pub mod turn;
#[cfg(target_os = "linux")]
pub mod shape;
#[cfg(target_os = "linux")]
pub mod audio;
#[cfg(target_os = "linux")]
pub mod engine;
pub mod cmds;
