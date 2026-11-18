//! GarminSync core: talks to Garmin watches and to Garmin's update service.

pub mod cache;
pub mod ciq;
pub mod device_xml;
pub mod filter;
pub mod fit;
pub mod installed;
pub mod maps;
pub mod paths;
pub mod updates;

#[cfg(windows)]
pub mod dump;
#[cfg(windows)]
pub mod install;
#[cfg(windows)]
pub mod mtp;
