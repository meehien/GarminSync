//! Reads a real .iq package: the ClassicAnalog watch face exported with the
//! Connect IQ SDK 9.3 for one device (fenix 9 Pro Solar 47mm, 006-B4955-00).

use std::path::PathBuf;

use garminsync_core::ciq::{self, Fit, Watch};

fn data() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("data")
}

#[test]
fn iq_package_matches_by_part_number() {
    let w9 = Watch { part_number: "006-B4955-00", description: "fenix 9 Pro - inReach, Solar, 47mm" };
    let found = ciq::scan(&[data()], &w9, &ciq::Devices::default()).found;
    let iq = found.iter().find(|f| f.kind == "iq").expect("the .iq is found");
    assert_eq!(iq.fit, Fit::Exact);
    assert_eq!(iq.app_type.as_deref(), Some("watchface"));
    assert_eq!(iq.uuid.as_deref(), Some("38b309aeeb0f47ce9654701c10d8b1a7"));
    // MD5 and size are of the watch's build inside the package, i.e. what
    // installing puts on the watch.
    assert_eq!(iq.build_size, Some(18444));
    assert_eq!(iq.md5.as_ref().map(|m| m.len()), Some(32));
    let (name, bytes) = ciq::payload(iq, w9.part_number).unwrap();
    assert_eq!(name, "ClassicAnalog.prg");
    // A .prg starts with its header section, magic 0xd000d00d.
    assert_eq!(&bytes[..4], &[0xd0, 0x00, 0xd0, 0x0d]);

    let w6 = Watch { part_number: "006-B3290-00", description: "fenix 6 Pro Solar" };
    let iq6 = ciq::scan(&[data()], &w6, &ciq::Devices::default()).found.into_iter().find(|f| f.kind == "iq").unwrap();
    assert_eq!(iq6.fit, Fit::Other);
    assert!(ciq::payload(&iq6, w6.part_number).is_err());
}
