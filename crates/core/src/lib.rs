//! GarminSync core: talks to Garmin watches and to Garmin's update service.

pub mod cache;
pub mod ciq;
pub mod connect;
pub mod device_xml;
pub mod devid;
pub mod dotnet;
pub mod filter;
pub mod fit;
pub mod installed;
pub mod keys;
pub mod maps;
pub mod paths;
pub mod playlist;
pub mod rmu;
pub mod updates;

pub mod dump;
pub mod install;
/// MTP: through Windows Portable Devices on Windows, over USB with libusb
/// elsewhere (macOS has no MTP stack); both have the same calls and ids.
#[cfg(windows)]
pub mod mtp;
#[cfg(not(windows))]
#[path = "mtp_usb.rs"]
pub mod mtp;
