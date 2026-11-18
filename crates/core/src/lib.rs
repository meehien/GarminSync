//! GarminSync core: talks to Garmin watches and to Garmin's update service.

pub mod cache;
pub mod ciq;
pub mod device_xml;
pub mod filter;
pub mod paths;
pub mod updates;

#[cfg(windows)]
pub mod dump;
#[cfg(windows)]
pub mod install;
#[cfg(windows)]
pub mod mtp;
