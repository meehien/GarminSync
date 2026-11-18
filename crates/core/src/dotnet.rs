//! String constants of a .NET assembly, by type and field name.
//!
//! A `const string` field keeps its value in the assembly's metadata
//! (Constant table, ECMA-335 II.22.9), so it can be read without running or
//! disassembling any code. Only the tables up to Constant are parsed, which
//! is all the lookup needs.

use std::collections::HashMap;

use anyhow::{Context, Result, anyhow, bail};

fn u16_at(b: &[u8], o: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(b.get(o..o + 2).ok_or_else(|| anyhow!("truncated at {o}"))?.try_into()?))
}

fn u32_at(b: &[u8], o: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(b.get(o..o + 4).ok_or_else(|| anyhow!("truncated at {o}"))?.try_into()?))
}

/// File offset of a relative virtual address, through the section table.
fn rva_to_offset(b: &[u8], rva: u32) -> Result<usize> {
    let pe = u32_at(b, 0x3c)? as usize;
    if b.get(pe..pe + 4) != Some(b"PE\0\0") {
        bail!("not a PE file");
    }
    let sections = u16_at(b, pe + 6)? as usize;
    let opt_size = u16_at(b, pe + 20)? as usize;
    let table = pe + 24 + opt_size;
    for i in 0..sections {
        let s = table + i * 40;
        let (vsize, va, raw_size, raw) = (u32_at(b, s + 8)?, u32_at(b, s + 12)?, u32_at(b, s + 16)?, u32_at(b, s + 20)?);
        if rva >= va && rva < va + vsize.max(raw_size) {
            return Ok((rva - va + raw) as usize);
        }
    }
    bail!("RVA {rva:#x} is in no section")
}

struct Tables<'a> {
    data: &'a [u8],
    strings: &'a [u8],
    blobs: &'a [u8],
    rows: [u32; 64],
    str_size: usize,
    guid_size: usize,
    blob_size: usize,
}

impl Tables<'_> {
    fn idx(&self, table: usize) -> usize {
        if self.rows[table] < 0x10000 { 2 } else { 4 }
    }

    /// Size of a coded index over these tables with `bits` tag bits.
    fn coded(&self, tables: &[usize], bits: u32) -> usize {
        let max = tables.iter().map(|&t| self.rows[t]).max().unwrap_or(0);
        if max < (1 << (16 - bits)) { 2 } else { 4 }
    }

    /// Row sizes of tables 0x00 to 0x0B (Module to Constant).
    fn row_sizes(&self) -> [usize; 12] {
        let (s, g, bl) = (self.str_size, self.guid_size, self.blob_size);
        let type_def_or_ref = self.coded(&[0x02, 0x01, 0x1b], 2);
        [
            2 + s + 3 * g,                                                   // Module
            self.coded(&[0x00, 0x1a, 0x23, 0x01], 2) + 2 * s,                 // TypeRef
            4 + 2 * s + type_def_or_ref + self.idx(0x04) + self.idx(0x06),     // TypeDef
            self.idx(0x04),                                                    // FieldPtr
            2 + s + bl,                                                        // Field
            self.idx(0x06),                                                    // MethodPtr
            4 + 2 + 2 + s + bl + self.idx(0x08),                               // MethodDef
            self.idx(0x08),                                                    // ParamPtr
            2 + 2 + s,                                                         // Param
            self.idx(0x02) + type_def_or_ref,                                  // InterfaceImpl
            self.coded(&[0x02, 0x01, 0x1a, 0x06, 0x1b], 3) + s + bl,           // MemberRef
            2 + self.coded(&[0x04, 0x08, 0x17], 2) + bl,                       // Constant
        ]
    }

    fn read(&self, o: usize, size: usize) -> Result<u32> {
        Ok(if size == 2 { u16_at(self.data, o)? as u32 } else { u32_at(self.data, o)? })
    }

    fn string(&self, i: u32) -> Result<&str> {
        let s = self.strings.get(i as usize..).ok_or_else(|| anyhow!("bad string index"))?;
        let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
        std::str::from_utf8(&s[..end]).context("string heap")
    }

    fn blob(&self, i: u32) -> Result<&[u8]> {
        let b = self.blobs.get(i as usize..).ok_or_else(|| anyhow!("bad blob index"))?;
        let (len, skip) = match b.first().copied().unwrap_or(0) {
            x if x & 0x80 == 0 => (x as usize, 1),
            x if x & 0xc0 == 0x80 => (((x as usize & 0x3f) << 8) | *b.get(1).unwrap_or(&0) as usize, 2),
            x => (
                ((x as usize & 0x1f) << 24) | (*b.get(1).unwrap_or(&0) as usize) << 16 | (*b.get(2).unwrap_or(&0) as usize) << 8 | *b.get(3).unwrap_or(&0) as usize,
                4,
            ),
        };
        b.get(skip..skip + len).ok_or_else(|| anyhow!("blob past the heap"))
    }
}

/// The values of these `const string` fields of the type named `type_name`
/// (without namespace). Fields that are missing or not strings are left out.
pub fn const_strings(assembly: &[u8], type_name: &str, fields: &[&str]) -> Result<HashMap<String, String>> {
    let b = assembly;
    let pe = u32_at(b, 0x3c)? as usize;
    let opt = pe + 24;
    let dirs = match u16_at(b, opt)? {
        0x10b => opt + 96,
        0x20b => opt + 112,
        m => bail!("unknown optional header {m:#x}"),
    };
    let cli_rva = u32_at(b, dirs + 14 * 8)?;
    if cli_rva == 0 {
        bail!("not a .NET assembly");
    }
    let cli = rva_to_offset(b, cli_rva)?;
    let md = rva_to_offset(b, u32_at(b, cli + 8)?)?;
    if u32_at(b, md)? != 0x424a_5342 {
        bail!("no metadata signature");
    }
    let vlen = u32_at(b, md + 12)? as usize;
    let mut p = md + 16 + vlen + 2;
    let streams = u16_at(b, p)? as usize;
    p += 2;
    let (mut tables_s, mut strings_s, mut blobs_s) = (None, None, None);
    for _ in 0..streams {
        let (off, size) = (u32_at(b, p)? as usize, u32_at(b, p + 4)? as usize);
        let name_start = p + 8;
        let name_end = b[name_start..].iter().position(|&c| c == 0).map(|e| name_start + e).ok_or_else(|| anyhow!("stream name"))?;
        let name = &b[name_start..name_end];
        let s = b.get(md + off..md + off + size).ok_or_else(|| anyhow!("stream past the file"))?;
        match name {
            b"#~" | b"#-" => tables_s = Some(s),
            b"#Strings" => strings_s = Some(s),
            b"#Blob" => blobs_s = Some(s),
            _ => {}
        }
        p = (name_end + 4) & !3;
    }
    let data = tables_s.ok_or_else(|| anyhow!("no #~ stream"))?;
    let heap = data[6];
    let valid = u64::from_le_bytes(data[8..16].try_into()?);
    let mut rows = [0u32; 64];
    let mut o = 24;
    for (t, r) in rows.iter_mut().enumerate() {
        if valid >> t & 1 == 1 {
            *r = u32_at(data, o)?;
            o += 4;
        }
    }
    let t = Tables {
        data,
        strings: strings_s.ok_or_else(|| anyhow!("no #Strings"))?,
        blobs: blobs_s.ok_or_else(|| anyhow!("no #Blob"))?,
        rows,
        str_size: if heap & 1 != 0 { 4 } else { 2 },
        guid_size: if heap & 2 != 0 { 4 } else { 2 },
        blob_size: if heap & 4 != 0 { 4 } else { 2 },
    };
    let sizes = t.row_sizes();
    let mut start = [0usize; 12];
    for i in 0..12 {
        start[i] = o;
        o += sizes[i] * t.rows[i] as usize;
    }

    // TypeDef: Flags, Name, Namespace, Extends, FieldList, MethodList.
    let td = |row: usize| -> Result<(u32, u32)> {
        let r = start[2] + row * sizes[2];
        let name = t.read(r + 4, t.str_size)?;
        let fl = r + 4 + 2 * t.str_size + t.coded(&[0x02, 0x01, 0x1b], 2);
        Ok((name, t.read(fl, t.idx(0x04))?))
    };
    let mut range = None;
    for row in 0..t.rows[2] as usize {
        let (name, first) = td(row)?;
        if t.string(name)? == type_name {
            let end = if row + 1 < t.rows[2] as usize { td(row + 1)?.1 } else { t.rows[4] + 1 };
            range = Some((first, end));
            break;
        }
    }
    let (first, end) = range.ok_or_else(|| anyhow!("type {type_name} not found"))?;
    let mut wanted: HashMap<u32, String> = HashMap::new();
    for f in first..end {
        let r = start[4] + (f as usize - 1) * sizes[4];
        let name = t.string(t.read(r + 2, t.str_size)?)?;
        if fields.contains(&name) {
            wanted.insert(f, name.to_string());
        }
    }

    // Constant: Type, pad, Parent (HasConstant: Field = tag 0), Value.
    let parent_size = t.coded(&[0x04, 0x08, 0x17], 2);
    let mut out = HashMap::new();
    for row in 0..t.rows[0x0b] as usize {
        let r = start[0x0b] + row * sizes[0x0b];
        let kind = data[r];
        let parent = t.read(r + 2, parent_size)?;
        if kind != 0x0e || parent & 3 != 0 {
            continue; // not a string, or not a field
        }
        if let Some(name) = wanted.get(&(parent >> 2)) {
            let v = t.blob(t.read(r + 2 + parent_size, t.blob_size)?)?;
            let utf16: Vec<u16> = v.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            out.insert(name.clone(), String::from_utf16(&utf16).context("constant")?);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_files_that_are_not_assemblies() {
        assert!(const_strings(b"MZ not really a PE file at all, just text", "X", &["Y"]).is_err());
        assert!(const_strings(&[0u8; 8], "X", &["Y"]).is_err());
    }
}
