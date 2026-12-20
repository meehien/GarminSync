//! Compiles the window (ui/app.slint). Two of its files are made here from
//! the Svelte page, which stays the one source of the design: icons.slint
//! from the icons of ui/src/Icon.svelte, css.slint from the colours (the
//! custom properties) of ui/src/app.css and ui/src/mac.css.

use std::path::{Path, PathBuf};

fn main() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/src");
    let gen_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("generated");
    std::fs::create_dir_all(&gen_dir).unwrap();
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", src.join(f).display());
        std::fs::read_to_string(src.join(f)).unwrap_or_else(|e| panic!("{f}: {e}"))
    };
    std::fs::write(gen_dir.join("icons.slint"), icons(&read("Icon.svelte"))).unwrap();
    std::fs::write(gen_dir.join("css.slint"), palette(&read("app.css"), &read("mac.css"))).unwrap();
    let cfg = slint_build::CompilerConfiguration::new().with_style("fluent-dark".into()).with_include_paths(vec![gen_dir]);
    slint_build::compile_with_config("ui/app.slint", cfg).expect("ui/app.slint");
}

/// `name="value"` pairs of an SVG element's attributes.
fn attrs(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(eq) = rest.find("=\"") {
        let name = rest[..eq].rsplit(|c: char| c.is_whitespace()).next().unwrap_or("").to_string();
        let after = &rest[eq + 2..];
        let end = after.find('"').unwrap_or(after.len());
        out.push((name, after[..end].to_string()));
        rest = &after[(end + 1).min(after.len())..];
    }
    out
}

fn n(v: f64) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The elements of one icon (rect, circle, path) as one path's commands.
fn commands(svg: &str) -> String {
    let mut parts = Vec::new();
    for el in svg.split('<').skip(1) {
        let tag: String = el.chars().take_while(|c| c.is_alphanumeric()).collect();
        let a = attrs(el);
        let g = |k: &str| a.iter().find(|(n, _)| n == k).map(|(_, v)| v.parse::<f64>().unwrap()).unwrap_or(0.0);
        match tag.as_str() {
            "rect" => {
                let (x, y, w, h, r) = (g("x"), g("y"), g("width"), g("height"), g("rx"));
                parts.push(if r == 0.0 {
                    format!("M{} {} H{} V{} H{} Z", n(x), n(y), n(x + w), n(y + h), n(x))
                } else {
                    let a = format!("A{} {} 0 0 1", n(r), n(r));
                    format!(
                        "M{} {} H{} {a} {} {} V{} {a} {} {} H{} {a} {} {} V{} {a} {} {} Z",
                        n(x + r), n(y), n(x + w - r), n(x + w), n(y + r), n(y + h - r), n(x + w - r), n(y + h),
                        n(x + r), n(x), n(y + h - r), n(y + r), n(x + r), n(y)
                    )
                });
            }
            "circle" => {
                let (cx, cy, r) = (g("cx"), g("cy"), g("r"));
                let a = format!("A{} {} 0 1 1", n(r), n(r));
                parts.push(format!("M{} {} {a} {} {} {a} {} {} Z", n(cx - r), n(cy), n(cx + r), n(cy), n(cx - r), n(cy)));
            }
            "path" => parts.push(a.iter().find(|(k, _)| k == "d").map(|(_, v)| v.clone()).unwrap_or_default()),
            _ => {}
        }
    }
    parts.join(" ")
}

fn icons(svelte: &str) -> String {
    let mut out = String::from("// Made by build.rs from ui/src/Icon.svelte: 16 px icons as path commands.\nexport global IconPaths {\n    public pure function get(name: string) -> string {\n");
    for line in svelte.lines() {
        let t = line.trim();
        let Some((name, rest)) = t.split_once(": '") else { continue };
        if !name.chars().all(|c| c.is_ascii_alphanumeric()) {
            continue;
        }
        let svg = rest.trim_end_matches(',').trim_end_matches('\'');
        out += &format!("        if name == \"{name}\" {{ return \"{}\"; }}\n", commands(svg));
    }
    out + "        return \"\";\n    }\n}\n"
}

/// The `--name: value;` custom properties of the first rule that has them
/// after `selector`.
fn vars(css: &str, selector: &str) -> Vec<(String, String)> {
    let start = css.find(selector).unwrap_or_else(|| panic!("no {selector}"));
    let body = &css[start..];
    let body = &body[body.find('{').unwrap() + 1..body.find('}').unwrap()];
    body.split(';')
        .filter_map(|d| {
            let (k, v) = d.trim().split_once(':')?;
            let k = k.trim().strip_prefix("--")?;
            Some((k.to_string(), v.trim().to_string()))
        })
        .collect()
}

/// A CSS colour (#rgb, #rrggbb, rgba(...)) as a Slint colour.
fn colour(v: &str) -> Option<String> {
    let v = v.trim();
    if v.starts_with('#') && v[1..].chars().all(|c| c.is_ascii_hexdigit()) {
        return Some(v.to_string());
    }
    let inner = v.strip_prefix("rgba(").or_else(|| v.strip_prefix("rgb("))?.strip_suffix(')')?;
    let p: Vec<&str> = inner.split(',').map(str::trim).collect();
    let a = p.get(3).map(|a| a.parse::<f64>().unwrap()).unwrap_or(1.0);
    Some(format!("rgba({}, {}, {}, {})", p[0], p[1], p[2], a))
}

fn palette(app: &str, mac: &str) -> String {
    let win = vars(app, ":root");
    let mac = vars(mac, "html.mac {");
    let mut out = String::from(
        "// Made by build.rs from the custom properties of ui/src/app.css (Windows) and ui/src/mac.css (macOS).\nexport global Css {\n    in-out property <bool> mac;\n",
    );
    for (k, v) in &win {
        let Some(w) = colour(v) else { continue };
        let m = mac.iter().find(|(n, _)| n == k).and_then(|(_, v)| colour(v)).unwrap_or(w.clone());
        out += &format!("    out property <color> {k}: mac ? {m} : {w};\n");
    }
    out + "}\n"
}
