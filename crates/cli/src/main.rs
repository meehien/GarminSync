use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use garminsync_core::device_xml::DeviceXml;
use garminsync_core::updates::{self, Action, Check, Service};

#[derive(Parser)]
#[command(name = "GarminSync-cli", version, about = "Update, back up and sync Garmin watches")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// List the MTP devices the system sees.
    Devices,
    /// Ask Garmin's update services what is newer than what the watch has
    /// (software and maps).
    Check {
        /// Read GarminDevice.xml from this file instead of the watch.
        #[arg(long)]
        xml: Option<PathBuf>,
        /// Also list what can be reinstalled and the maps not on the watch.
        #[arg(long)]
        all: bool,
        #[arg(long)]
        device: Option<String>,
    },
    /// Download and install every update (or only the items named).
    Update {
        /// Part numbers, map:<region part number> for a map, or
        /// rmu:<product> for a map of the older map service, as `check` lists
        /// them (default: every update).
        parts: Vec<String>,
        /// Show what would be done, change nothing.
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        device: Option<String>,
    },
    /// Download offered parts into a folder, MD5 checked, without touching
    /// the watch (default: the system software).
    Fetch {
        /// Output folder (created).
        out: PathBuf,
        /// Part numbers (default: the system software, file type Firmware
        /// whose target is GUPDATE.*).
        parts: Vec<String>,
        /// Read GarminDevice.xml from this file instead of the watch.
        #[arg(long)]
        xml: Option<PathBuf>,
        #[arg(long)]
        device: Option<String>,
    },
    /// Copy everything on a device, with all its properties, into a folder.
    Dump {
        /// Output folder (created).
        out: PathBuf,
        #[arg(long)]
        device: Option<String>,
        /// Keep files already copied with the right size (continue a dump).
        #[arg(long)]
        resume: bool,
        /// Only Garmin system parts: firmware, configuration, diagnostics.
        /// No music, maps, activities or health data.
        #[arg(long)]
        system: bool,
    },
    /// List the Connect IQ apps (.prg, .iq) in folders and whether they fit the watch.
    Apps {
        folders: Vec<PathBuf>,
        #[arg(long)]
        device: Option<String>,
    },
    /// Put a Connect IQ app (.prg, or the watch's build from an .iq) into GARMIN/Apps.
    InstallApp {
        file: PathBuf,
        #[arg(long)]
        device: Option<String>,
    },
    /// List the Connect IQ apps installed on the watch (from GARMIN/Apps/OUT.BIN).
    Installed {
        /// Every entry in the watch's order (built-in apps, glances and
        /// activities too), with its kind and whether it is in the menu.
        #[arg(long)]
        all: bool,
        #[arg(long)]
        device: Option<String>,
    },
    /// Ask the watch to remove installed apps (by name or UUID); it does so
    /// when it is disconnected.
    RemoveApp {
        apps: Vec<String>,
        #[arg(long)]
        device: Option<String>,
    },
    /// Put a file into a folder on the watch (created where missing), e.g. an
    /// app's settings into GARMIN/Apps/SETTINGS. A file of the same name is
    /// replaced only once the new one is complete.
    Put {
        file: PathBuf,
        dir: String,
        #[arg(long)]
        device: Option<String>,
    },
    /// Measure writing to the watch: a test file of `mb` MiB at the storage
    /// root, once per chunk size (KiB; 0 = the driver's optimal size), deleted
    /// after each run.
    BenchWrite {
        #[arg(long, default_value_t = 64)]
        mb: u64,
        #[arg(long, value_delimiter = ',', default_value = "0,64,256,1024,4096")]
        chunks: Vec<usize>,
        #[arg(long)]
        device: Option<String>,
    },
    /// Put the watch's apps, glances and activities back into the order of an
    /// OUT.BIN from a backup (GARMIN/Apps/OUT.BIN); applied on disconnect.
    RestoreOrder {
        out_bin: PathBuf,
        #[arg(long)]
        device: Option<String>,
    },
    /// Import the keys of Garmin's services from an installed Garmin Express
    /// into GarminSyncData/garmin-keys.json.
    ImportKeys {
        /// Express's folder (default: its usual place under Program Files).
        dir: Option<PathBuf>,
    },
    /// Show the keys GarminSync uses (secrets shortened).
    Keys,
    /// List an object by its MTP id (e.g. o100007A) with its properties and
    /// children, the ones the watch hides from the normal listing included.
    LsId {
        id: String,
        #[arg(long)]
        device: Option<String>,
    },
    /// What the Garmin sign-in gives for the watch, read only: account,
    /// registration, store app updates, where activities go, and how many of
    /// the watch's activities Connect has.
    ConnectStatus {
        #[arg(long)]
        device: Option<String>,
    },
    /// Delete one file on the watch (not a folder).
    Rm {
        path: String,
        #[arg(long)]
        device: Option<String>,
    },
    /// List what is below a folder on the watch (names and sizes only).
    Ls {
        path: String,
        #[arg(long)]
        device: Option<String>,
    },
    /// Print the first bytes of a file on the watch in hex.
    Head {
        path: String,
        #[arg(default_value_t = 256)]
        bytes: usize,
        #[arg(long)]
        device: Option<String>,
    },
    /// Print the watches every time the system reports a device change, until
    /// Ctrl+C (the same notification code the app uses).
    Watch,
    /// Write, replace, read back and delete a file in GARMIN/GarminSync-test.
    WriteTest {
        #[arg(long)]
        device: Option<String>,
    },
}

fn short(s: &str) -> String {
    if s.len() <= 6 { "*".repeat(s.len()) } else { format!("{}…{} ({} chars)", &s[..3], &s[s.len() - 2..], s.len()) }
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::ImportKeys { dir } => {
            use garminsync_core::keys;
            let dir = dir.unwrap_or_else(|| PathBuf::from(keys::EXPRESS_DIR));
            let k = keys::import_from_express(&dir, &keys::load())?;
            keys::save(&k)?;
            println!("keys imported from {} ({})", dir.display(), k.source);
            Ok(())
        }
        Cmd::Keys => {
            let k = garminsync_core::keys::load();
            println!("client_id {}\nsso_app_id {}\ndi_client_id {}\nupload_client_id {}", k.client_id, k.sso_app_id, k.di_client_id, k.upload_client_id);
            println!("consumer_key {}\nconsumer_secret {}\ndownload_salt {}\nsource {}", short(&k.consumer_key), short(&k.consumer_secret), short(&k.download_salt), k.source);
            Ok(())
        }
        Cmd::Check { xml: Some(xml), all, .. } => {
            let dev = DeviceXml::parse(&std::fs::read_to_string(xml)?)?;
            print_check(&Check::run(&Service::new("en-GB"), &dev)?, all);
            Ok(())
        }
        Cmd::Fetch { out, parts, xml: Some(xml), .. } => fetch(&DeviceXml::parse(&std::fs::read_to_string(xml)?)?, &parts, &out),
        cmd => run(cmd),
    }
}

/// Downloads the chosen parts with their metadata entries into `out`, under
/// their target paths on the watch, and writes what was fetched to fetch.json.
fn fetch(dev: &DeviceXml, parts: &[String], out: &std::path::Path) -> Result<()> {
    use std::io::Write;
    let check = Check::run(&Service::new("en-GB"), dev)?;
    let salt = garminsync_core::keys::load().download_salt;
    let want = |u: &updates::SoftwareUpdate| {
        let base = u.part_number.trim_end_matches("-META");
        if parts.is_empty() {
            let main = check.software.iter().find(|m| m.part_number == base);
            main.is_some_and(|m| m.data_type == "Firmware" && m.installation.file_name.to_ascii_uppercase().starts_with("GUPDATE."))
        } else {
            parts.iter().any(|p| p.eq_ignore_ascii_case(base))
        }
    };
    let mut got = Vec::new();
    let mut dl = garminsync_core::cache::Downloads::default();
    for u in check.software.iter().filter(|u| want(u)) {
        let (dir, name) = u.target();
        let r = u.remote();
        let local = dl.fetch(&r, &salt, &mut |n, t| {
            print!("\r{} {:.1}/{:.1} MB", u.part_number, n as f64 / 1e6, t as f64 / 1e6);
            let _ = std::io::stdout().flush();
        })?;
        println!();
        let d = out.join(&dir);
        std::fs::create_dir_all(&d)?;
        std::fs::copy(&local, d.join(&name))?;
        dl.finished();
        got.push(serde_json::json!({"part": u.part_number, "version": u.shown_version(), "name": u.product_name,
            "type": u.data_type, "target": format!("{dir}/{name}"), "url": r.urls[0], "md5": r.md5, "size": r.size,
            "notes": u.release_notes.iter().flat_map(|n| n.change_log.clone()).collect::<Vec<_>>()}));
    }
    if got.is_empty() {
        bail!("nothing matched");
    }
    std::fs::write(out.join("fetch.json"), serde_json::to_vec_pretty(&got)?)?;
    println!("{} files into {}", got.len(), out.display());
    Ok(())
}

fn print_check(c: &Check, all: bool) {
    let x = &c.xml;
    println!("{} ({}), software {}, maps: {}", x.description, x.part_number, x.software_version,
        match c.map_service().as_str() { s @ ("universal" | "legacy" | "none") => s.to_string(), _ if c.map_error.is_some() => "not checked".into(), s => format!("{s} (not supported yet)") });
    if let Some(e) = &c.map_error {
        println!("maps not checked: {e}");
    }
    let offers = c.offers();
    for o in offers.iter().filter(|o| all || o.action == Action::Update) {
        println!(
            "{:?}\t{}\t{} -> {}\t{:.1} MB\t{}",
            o.action, o.key, o.installed.as_deref().unwrap_or("-"), o.offered, o.size as f64 / 1e6, o.name
        );
    }
    let ups = offers.iter().filter(|o| o.action == Action::Update).count();
    println!("{} items offered, {} updates", offers.len(), ups);
}

fn pick(device: &Option<String>) -> Result<garminsync_core::mtp::DeviceInfo> {
    let all = garminsync_core::mtp::devices()?;
    let mut pick: Vec<_> = all
        .into_iter()
        .filter(|d| match device {
            Some(s) => {
                let s = s.to_lowercase();
                d.name.to_lowercase().contains(&s) || d.id.to_lowercase().contains(&s)
            }
            None => garminsync_core::mtp::is_garmin(&d.id),
        })
        .collect();
    match pick.len() {
        1 => Ok(pick.remove(0)),
        0 => bail!("no matching device; `GarminSync-cli devices` lists them"),
        _ => bail!("several devices match; choose one with --device"),
    }
}

fn run(cmd: Cmd) -> Result<()> {
    use std::io::Write;
    use garminsync_core::{dump, mtp};

    let read_xml = |dev: &mtp::Device| -> Result<DeviceXml> {
        DeviceXml::parse(&String::from_utf8(dev.read_path("GARMIN/GarminDevice.xml")?)?)
    };
    match cmd {
        Cmd::Devices => {
            for d in mtp::devices()? {
                println!("{}\t{}", d.name, d.id);
            }
        }
        Cmd::Check { all, device, .. } => {
            let dev = mtp::Device::open(&pick(&device)?.id, false)?;
            let mut c = Check::run(&Service::new("en-GB"), &read_xml(&dev)?)?;
            garminsync_core::install::mark_present(&dev, &mut c)?;
            print_check(&c, all);
        }
        Cmd::Update { parts, dry_run, device } => {
            let dev = mtp::Device::open(&pick(&device)?.id, !dry_run)?;
            let svc = Service::new("en-GB");
            let mut check = Check::run(&svc, &read_xml(&dev)?)?;
            garminsync_core::install::mark_present(&dev, &mut check)?;
            let offers = check.offers();
            let todo: Vec<_> = offers
                .iter()
                .filter(|o| if parts.is_empty() { o.action == Action::Update } else { parts.iter().any(|p| o.key.eq_ignore_ascii_case(p)) })
                .collect();
            if todo.is_empty() {
                println!("{}: nothing to update", check.xml.description);
                return Ok(());
            }
            for o in &todo {
                println!("{:?} {} {} -> {}: {}", o.action, o.key, o.installed.as_deref().unwrap_or("-"), o.offered, o.target);
            }
            if !dry_run {
                use garminsync_core::install::{Progress, install};
                let keys: Vec<String> = todo.iter().map(|o| o.key.clone()).collect();
                let salt = garminsync_core::keys::load().download_salt;
                if salt.is_empty() && todo.iter().any(|o| o.map) {
                    bail!("map downloads need the keys: run `GarminSync-cli import-keys` first");
                }
                install(&dev, &svc, &check, &keys, &salt, &mut |p| {
                    match p {
                        Progress::Download { part, done, total } => print!("\r{part}: download {:.1}/{:.1} MB   ", done as f64 / 1e6, total as f64 / 1e6),
                        Progress::Transfer { part, done, total } => print!("\r{part}: to watch {:.1}/{:.1} MB   ", done as f64 / 1e6, total as f64 / 1e6),
                        Progress::Installed { part } => println!("\r{part}: installed                    "),
                    }
                    let _ = std::io::stdout().flush();
                })?;
                println!("Done. Disconnect the watch: it installs system software on its own after that.");
            }
        }
        Cmd::Fetch { out, parts, device, .. } => {
            let dev = mtp::Device::open(&pick(&device)?.id, false)?;
            fetch(&read_xml(&dev)?, &parts, &out)?;
        }
        Cmd::Dump { out, device, resume, system } => {
            let d = pick(&device)?;
            let dev = mtp::Device::open(&d.id, false)?;
            std::fs::create_dir_all(&out)?;
            let mut logf = std::fs::OpenOptions::new().create(true).append(true).open(out.join("dump.log"))?;
            let mut log = |s: &str| {
                println!("{s}");
                let _ = std::io::stdout().flush();
                let _ = writeln!(logf, "{s}");
            };
            dump::dump(&dev, &out, &dump::Options { skip_existing: resume, system_only: system }, &mut log)?;
        }
        Cmd::Apps { folders, device } => {
            use garminsync_core::ciq;
            let dev = mtp::Device::open(&pick(&device)?.id, false)?;
            let x = read_xml(&dev)?;
            let w = ciq::Watch { part_number: &x.part_number, description: &x.description };
            println!("{} ({})", x.description, x.part_number);
            let scan = ciq::scan(&folders, &w, &ciq::devices(true));
            for f in &scan.found {
                println!("{:?}\t{}\t{}\t{}", f.fit, f.name, f.built_for, f.path.display());
            }
            if let Some(why) = scan.stopped {
                println!("scan {why}");
            }
        }
        Cmd::InstallApp { file, device } => {
            use garminsync_core::ciq;
            let dev = mtp::Device::open(&pick(&device)?.id, true)?;
            let x = read_xml(&dev)?;
            let w = ciq::Watch { part_number: &x.part_number, description: &x.description };
            let dir = file.parent().map(|p| p.to_path_buf()).unwrap_or_default();
            let f = ciq::scan(&[dir], &w, &ciq::devices(false)).found.into_iter().find(|f| f.path == file).ok_or_else(|| anyhow::anyhow!("{} is not a .prg or .iq", file.display()))?;
            let (name, bytes) = ciq::payload(&f, &x.part_number)?;
            dev.replace_file("GARMIN/Apps", &name, bytes.len() as u64, &mut &bytes[..], &mut |_| {})?;
            println!("GARMIN/Apps/{name} ({} bytes, {:?}); disconnect the watch to install it", bytes.len(), f.fit);
        }
        Cmd::Installed { all: true, device } => {
            let dev = mtp::Device::open(&pick(&device)?.id, false)?;
            for (i, e) in garminsync_core::installed::entries(&dev.read_path("GARMIN/Apps/OUT.BIN")?)?.iter().enumerate() {
                println!("{i}\tkind {}\t{}\t{}\t{}", e.kind, if e.in_menu { "menu" } else { "-" }, e.name, e.uuid);
            }
        }
        Cmd::Installed { device, .. } => {
            let dev = mtp::Device::open(&pick(&device)?.id, false)?;
            for a in garminsync_core::installed::parse(&dev.read_path("GARMIN/Apps/OUT.BIN")?)? {
                println!("{}\t{}\tkind {}\tversion {}\t{} bytes\t{}", a.name, a.file_name, a.kind, a.version, a.size, a.uuid);
            }
            if let Some(o) = dev.find("GARMIN/Apps")? {
                for c in dev.children(&o.id)? {
                    if !c.is_folder {
                        println!("file GARMIN/Apps/{} {} bytes", c.name, c.size.unwrap_or(0));
                    }
                }
            }
        }
        Cmd::RemoveApp { apps, device } => {
            use garminsync_core::installed;
            let dev = mtp::Device::open(&pick(&device)?.id, true)?;
            let out = dev.read_path("GARMIN/Apps/OUT.BIN")?;
            let all = installed::parse(&out)?;
            let mut uuids = Vec::new();
            for want in &apps {
                let a = all
                    .iter()
                    .find(|a| a.uuid.eq_ignore_ascii_case(want) || a.name.eq_ignore_ascii_case(want))
                    .ok_or_else(|| anyhow::anyhow!("{want} is not installed"))?;
                uuids.push(a.uuid.clone());
            }
            for f in garminsync_core::install::remove_apps(&dev, &read_xml(&dev)?, &uuids)? {
                println!("deleted {f}");
            }
            println!("GARMIN/Apps/IN.BIN written; disconnect the watch to remove {}", apps.join(", "));
        }
        Cmd::Put { file, dir, device } => {
            let name = file.file_name().and_then(|n| n.to_str()).ok_or_else(|| anyhow::anyhow!("{}: no file name", file.display()))?;
            let bytes = std::fs::read(&file).with_context(|| format!("read {}", file.display()))?;
            let dir = dir.trim_matches('/');
            let dev = mtp::Device::open(&pick(&device)?.id, true)?;
            dev.replace_file(dir, name, bytes.len() as u64, &mut &bytes[..], &mut |_| {})?;
            println!("{dir}/{name} ({} bytes)", bytes.len());
        }
        Cmd::BenchWrite { mb, chunks, device } => {
            let dev = mtp::Device::open(&pick(&device)?.id, true)?;
            let root = dev.storage()?.id;
            let size = mb << 20;
            let data: Vec<u8> = (0..size).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
            let name = "GarminSync-bench.bin";
            for c in chunks {
                if let Some(o) = dev.child(&root, name)? {
                    dev.delete(&o.id)?;
                }
                let t = std::time::Instant::now();
                let (id, optimal) = dev.write_file_with(&root, name, size, &mut &data[..], &mut |_| {}, (c > 0).then_some(c << 10))?;
                let s = t.elapsed().as_secs_f64();
                dev.delete(&id)?;
                let used = if c > 0 { format!("{c} KiB") } else { "optimal".to_string() };
                println!("chunk {used}: {mb} MiB in {s:.1} s = {:.1} MB/s (driver optimal {} KiB)", size as f64 / s / 1e6, optimal >> 10);
            }
        }
        Cmd::RestoreOrder { out_bin, device } => {
            let reference = std::fs::read(&out_bin)?;
            let dev = mtp::Device::open(&pick(&device)?.id, true)?;
            if dev.find("GARMIN/Apps/IN.BIN")?.is_some() {
                bail!("changes to the apps are already waiting for a disconnect; disconnect the watch first");
            }
            let out = dev.read_path("GARMIN/Apps/OUT.BIN")?;
            let req = garminsync_core::installed::order_like(&out, &reference)?;
            dev.replace_file("GARMIN/Apps", "IN.BIN", req.len() as u64, &mut &req[..], &mut |_| {})?;
            println!("GARMIN/Apps/IN.BIN written; disconnect the watch to apply the order");
        }
        Cmd::Rm { path, device } => {
            let dev = mtp::Device::open(&pick(&device)?.id, true)?;
            let o = dev.find(&path)?.ok_or_else(|| anyhow::anyhow!("{path}: not on the watch"))?;
            if o.is_folder || o.is_functional {
                bail!("{path} is a folder");
            }
            dev.delete(&o.id)?;
            println!("deleted {path}");
        }
        Cmd::Ls { path, device } => {
            let dev = mtp::Device::open(&pick(&device)?.id, false)?;
            for (p, o) in dev.walk(&path)? {
                println!("{}\t{}\t{}\t{}", if o.is_folder { "d" } else { "f" }, o.size.unwrap_or(0), p, o.id);
            }
        }
        Cmd::Head { path, bytes, device } => {
            let dev = mtp::Device::open(&pick(&device)?.id, false)?;
            let o = dev.find(&path)?.ok_or_else(|| anyhow::anyhow!("{path}: not on the watch"))?;
            let b = dev.read_head(&o.id, bytes)?;
            println!("{}", hex::encode(b));
        }
        Cmd::Watch => {
            let print = || match mtp::devices() {
                Ok(d) => {
                    let names: Vec<String> = d.iter().filter(|d| garminsync_core::mtp::is_garmin(&d.id)).map(|d| garminsync_core::mtp::watch_name(&d.id, &d.name)).collect();
                    println!("devices: {} watch(es) {:?}, {} in Garmin mode", names.len(), names, mtp::garmin_mode_count());
                    let _ = std::io::stdout().flush();
                }
                Err(e) => println!("devices: error {e:#}"),
            };
            print();
            let _w = mtp::watch_devices(print)?;
            loop {
                std::thread::park();
            }
        }
        Cmd::WriteTest { device } => {
            let dev = mtp::Device::open(&pick(&device)?.id, true)?;
            let dir = "GARMIN/GarminSync-test";
            let a = b"GarminSync write test, first version\r\n".to_vec();
            let b = b"GarminSync write test, second version (replaced)\r\n".to_vec();
            dev.replace_file(dir, "hello.txt", a.len() as u64, &mut &a[..], &mut |_| {})?;
            let back = dev.read_path(&format!("{dir}/hello.txt"))?;
            println!("write: {}", if back == a { "ok" } else { "MISMATCH" });
            dev.replace_file(dir, "hello.txt", b.len() as u64, &mut &b[..], &mut |_| {})?;
            let back = dev.read_path(&format!("{dir}/hello.txt"))?;
            println!("replace: {}", if back == b { "ok" } else { "MISMATCH" });
            let folder = dev.find(dir)?.expect("test folder");
            let left: Vec<String> = dev.children(&folder.id)?.into_iter().map(|o| o.name).collect();
            println!("folder holds: {left:?}");
            for o in dev.children(&folder.id)? {
                dev.delete(&o.id)?;
            }
            dev.delete(&folder.id)?;
            println!("cleanup: {}", if dev.find(dir)?.is_none() { "ok" } else { "FOLDER STILL THERE" });
        }
        Cmd::ImportKeys { .. } | Cmd::Keys => unreachable!("handled in main"),
        Cmd::LsId { id, device } => {
            // Vendor MTP operations need the device open for writing.
            let dev = mtp::Device::open(&pick(&device)?.id, true)?;
            for (k, v) in dev.properties(&id)? {
                if k.starts_with("object.") {
                    println!("{k} = {v}");
                }
            }
            for o in dev.all_children(&dev.object(&id)?)? {
                println!("{}\t{}\t{}\t{}", if o.is_folder { "d" } else { "f" }, o.size.unwrap_or(0), o.name, o.id);
            }
        }
        Cmd::ConnectStatus { device } => {
            use garminsync_core::{connect, fit, installed, keys};
            let k = keys::load();
            let auth = connect::load_auth().ok_or_else(|| anyhow::anyhow!("not signed in (sign in from the app)"))?;
            let conn = connect::Connect::new(&k, &auth, "en-GB");
            println!("account: {}", conn.account_name()?);
            let dev = mtp::Device::open(&pick(&device)?.id, false)?;
            let x = read_xml(&dev)?;
            println!("registered to it: {}", conn.registered(&x.unit_id)?);
            let out = dev.read_path("GARMIN/Apps/OUT.BIN")?;
            let apps: Vec<(String, u64, String)> = installed::entries(&out)?
                .into_iter()
                .filter(|e| e.ciq && !connect::is_builtin(&e.uuid))
                .map(|e| (e.uuid, e.version, e.name))
                .collect();
            let items = conn.iq_updates(&x.part_number, &apps.iter().map(|(u, v, _)| (u.clone(), *v)).collect::<Vec<_>>())?;
            println!("store apps checked: {} ({}), store answered for {}", apps.len(), apps.iter().map(|a| a.2.as_str()).collect::<Vec<_>>().join(", "), items.len());
            for i in &items {
                let have = apps.iter().find(|(u, ..)| connect::app_guid(u) == i.app_id.to_ascii_lowercase()).map(|a| a.1);
                println!("  {} installed {:?} latest {} ({})", i.name, have, i.latest_internal_version_number, i.latest_version_name);
            }
            let places = conn.upload_locations(&x.unit_id, "00000000-0000-0000-0000-000000000000")?;
            let mut kinds: Vec<&str> = places.iter().map(|p| p.0.as_str()).collect();
            kinds.dedup();
            println!("upload settings: {} places for {}", places.len(), kinds.join(" "));
            let mut by_watch: std::collections::BTreeMap<String, Vec<u32>> = Default::default();
            for (_, o) in dev.walk("GARMIN/Activity")?.into_iter().filter(|(p, o)| !o.is_folder && p.to_ascii_lowercase().ends_with(".fit")) {
                let mut b = Vec::new();
                dev.read_to(&o.id, &mut b, &mut |_| {})?;
                if let Ok(fit::Summary { created: Some(c), recorded_by, .. }) = fit::summary(&b) {
                    by_watch.entry(recorded_by.map_or_else(|| x.unit_id.clone(), |b| b.to_string())).or_default().push(c);
                }
            }
            for (watch, created) in &by_watch {
                let m = conn.activity_matches(watch, created)?;
                let whose = if *watch == x.unit_id { "this watch".to_string() } else { format!("watch ...{}", &watch[watch.len().saturating_sub(4)..]) };
                println!("activities recorded by {whose}: {}, in Connect: {}", created.len(), m.values().filter(|v| v.is_some()).count());
            }
        }
    }
    Ok(())
}

