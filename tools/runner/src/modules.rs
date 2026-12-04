// Copyright (c) 2026 tre4surehunter9
//! The firmware bundle (palladium-firmware): the kernel's loadable modules,
//! built for one kernel, and the firmware files drivers load, packed into
//! the initramfs (the bootloader's ramdisk): modules/VERSION/ (mounted at
//! /lib/modules) and firmware/ (at /lib/firmware).
//!
//! Each crate in modules/ (modules/NAME/src/lib.rs) is compiled with rustc
//! against the exact library crate (libpalladiumos-*.rlib) the kernel was
//! linked from, into one relocatable object. Then "modpost" (as Linux's):
//! every kernel symbol it uses is looked up in the kernel's ELF and written
//! into the object as an absolute address, and the kernel's build ID goes
//! into its .palladium_build section, which the kernel checks when loading
//! it (src/module.rs). The result, NAME.ko, only loads into that kernel.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Build the modules for `kernel` and pack them into an initramfs. None
/// when there are none, or they don't fit this kernel (the kernel's own
/// unit tests are a different build of the library).
pub fn initramfs_for(kernel: &Path, root: &Path) -> Option<PathBuf> {
    match build(kernel, root) {
        Ok(path) => path,
        Err(e) => {
            eprintln!("palladium-runner: no kernel modules: {e}");
            None
        }
    }
}

/// The crates `kernel` was linked from, as cargo built them: its library
/// crate, core, alloc and compiler_builtins, and every crate's folder (the
/// library's own dependencies are found there by their hash).
struct Crates {
    kernel_lib: PathBuf,
    core: PathBuf,
    alloc: PathBuf,
    builtins: PathBuf,
    search: Vec<PathBuf>,
    release: bool,
}

/// What cargo built `kernel` from, read from its fingerprints: each build
/// unit (target/x86_64-palladiumos/PROFILE/build/CRATE/HASH) has a
/// fingerprint folder, whose JSON lists the units it depends on by their
/// fingerprints (each unit's own fingerprint file has its value, in
/// little-endian hex). None: it isn't linked from the library crate (the
/// library's own unit tests).
fn crates_of(kernel: &Path) -> Result<Option<Crates>, String> {
    let kernel = kernel.canonicalize().map_err(|e| e.to_string())?;
    let profile = kernel
        .ancestors()
        .find(|d| d.parent().is_some_and(|p| p.file_name().is_some_and(|n| n == "x86_64-palladiumos")))
        .ok_or("the kernel isn't in a cargo build folder")?
        .to_path_buf();
    let build = profile.join("build");
    let release = profile.file_name().is_some_and(|n| n == "release");
    // The kernel's unit: the one it was built in (cargo test's kernels), or
    // whose binary it's a copy of (target/.../release/palladiumos).
    let unit = if kernel.parent().is_some_and(|p| p.ends_with("out")) {
        kernel.parent().and_then(|p| p.parent()).map(Path::to_path_buf)
    } else {
        use std::os::unix::fs::MetadataExt;
        let meta = fs::metadata(&kernel).map_err(|e| e.to_string())?;
        let name = kernel.file_name().unwrap().to_string_lossy().into_owned();
        let same = |p: &Path| {
            fs::metadata(p).is_ok_and(|m| {
                (m.ino() == meta.ino() && m.dev() == meta.dev())
                    || (m.len() == meta.len() && fs::read(p).ok() == fs::read(&kernel).ok())
            })
        };
        let mut found = None;
        for u in fs::read_dir(build.join("palladiumos")).map_err(|e| e.to_string())?.flatten() {
            let out = u.path().join("out");
            let hashed = out.join(format!("{name}-{}", u.file_name().to_string_lossy()));
            if same(&out.join(&name)) || same(&hashed) {
                found = Some(u.path());
                break;
            }
        }
        found
    };
    let unit = unit.ok_or("can't tell which build of the kernel this is")?;
    let deps = unit_deps(&unit)?;
    let Some(&lib_fp) = deps.get("palladiumos") else { return Ok(None) };
    let lib_unit = unit_with(&build.join("palladiumos"), "lib-palladiumos", lib_fp).ok_or("the kernel library's build is gone")?;
    let lib_deps = unit_deps(&lib_unit)?;
    let find = |name: &str| -> Result<PathBuf, String> {
        let fp = *lib_deps.get(name).ok_or(format!("the kernel library doesn't use {name}"))?;
        let u = unit_with(&build.join(name), &format!("lib-{name}"), fp).ok_or(format!("{name}'s build is gone"))?;
        rlib_in(&u).ok_or(format!("no {name} library in {}", u.display()))
    };
    // Every crate's folder: the kernel's target's, and the host's (procedural
    // macros some dependencies use, like rustversion).
    let mut search = Vec::new();
    let host = profile.parent().and_then(Path::parent).map(|t| t.join(profile.file_name().unwrap()).join("build"));
    for c in fs::read_dir(&build).map_err(|e| e.to_string())?.flatten().chain(host.iter().flat_map(|h| fs::read_dir(h).into_iter().flatten().flatten())) {
        for u in fs::read_dir(c.path()).into_iter().flatten().flatten() {
            if u.path().join("out").is_dir() {
                search.push(u.path().join("out"));
            }
        }
    }
    Ok(Some(Crates {
        kernel_lib: rlib_in(&lib_unit).ok_or("no libpalladiumos rlib")?,
        core: find("core")?,
        alloc: find("alloc")?,
        builtins: find("compiler_builtins")?,
        search,
        release,
    }))
}

/// The dependencies a build unit's fingerprint lists: name -> fingerprint.
fn unit_deps(unit: &Path) -> Result<HashMap<String, u64>, String> {
    let fpdir = unit.join("fingerprint");
    let json = fs::read_dir(&fpdir)
        .map_err(|e| format!("{}: {e}", fpdir.display()))?
        .flatten()
        .find(|e| e.file_name().to_string_lossy().ends_with(".json"))
        .and_then(|e| fs::read_to_string(e.path()).ok())
        .ok_or("no fingerprint")?;
    // "deps":[[N,"name",false,FINGERPRINT],...]
    let start = json.find("\"deps\":[").ok_or("no deps in the fingerprint")? + 8;
    let mut out = HashMap::new();
    let mut rest = &json[start..];
    while let Some(open) = rest.find('[') {
        let close = rest[open..].find(']').map(|c| open + c).ok_or("bad fingerprint")?;
        if rest[..open].contains(']') {
            break; // the end of the list
        }
        let fields: Vec<&str> = rest[open + 1..close].split(',').collect();
        if fields.len() >= 4 {
            if let Ok(fp) = fields[fields.len() - 1].trim().parse::<u64>() {
                out.insert(fields[1].trim().trim_matches('"').to_string(), fp);
            }
        }
        rest = &rest[close + 1..];
    }
    Ok(out)
}

/// The unit in `crate_dir` whose fingerprint file `file` holds `fp`.
fn unit_with(crate_dir: &Path, file: &str, fp: u64) -> Option<PathBuf> {
    let want: String = fp.to_le_bytes().iter().map(|b| format!("{b:02x}")).collect();
    fs::read_dir(crate_dir)
        .ok()?
        .flatten()
        .find(|u| fs::read_to_string(u.path().join("fingerprint").join(file)).is_ok_and(|s| s.trim() == want))
        .map(|u| u.path())
}

/// A crate's full metadata: its .rmeta (newer rustc keeps only a stub in
/// the .rlib), or the .rlib itself.
fn meta(rlib: &Path) -> PathBuf {
    let rmeta = rlib.with_extension("rmeta");
    if rmeta.is_file() { rmeta } else { rlib.to_path_buf() }
}

fn rlib_in(unit: &Path) -> Option<PathBuf> {
    fs::read_dir(unit.join("out"))
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "rlib"))
}

fn build(kernel: &Path, root: &Path) -> Result<Option<PathBuf>, String> {
    let sources = root.join("modules");
    let mut names: Vec<String> = match fs::read_dir(&sources) {
        Ok(d) => d
            .flatten()
            .filter(|e| e.path().join("src/lib.rs").is_file())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect(),
        Err(_) => return Ok(None),
    };
    if names.is_empty() {
        return Ok(None);
    }
    names.sort();
    let kernel_elf = fs::read(kernel).map_err(|e| format!("{}: {e}", kernel.display()))?;
    let elf = Elf::parse(&kernel_elf)?;
    let build_id = elf.build_id().ok_or("the kernel has no build ID (link it with --build-id)")?;
    let symbols = elf.symbols();
    // (Test kernels that never load modules don't have the loader.)
    if !symbols.keys().any(|k| k.contains("11palladiumos6module4load")) {
        return Ok(None);
    }

    let Some(crates) = crates_of(kernel)? else { return Ok(None) };
    let Crates { kernel_lib, core, alloc, builtins, search, release } = crates;

    let work = root.join("target/modules");
    fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let version = kernel_version(root);
    let id_hex: String = build_id.iter().map(|b| format!("{b:02x}")).collect();
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let (mut modules, mut aliases) = (Vec::new(), String::new());
    for name in &names {
        let src = sources.join(name).join("src/lib.rs");
        // The object depends only on the source and the library: one per
        // library build, shared by every kernel linked from it.
        let lib_tag = kernel_lib.file_stem().unwrap().to_string_lossy().into_owned();
        let obj = work.join(format!("{name}-{lib_tag}.o"));
        let stale = |p: &Path| mtime(p).is_none_or(|t| Some(t) < mtime(&src).max(mtime(&kernel_lib)));
        if stale(&obj) {
            let mut cmd = Command::new("rustc");
            cmd.current_dir(root)
                .args(["--edition", "2024", "--crate-type", "lib", "--crate-name", &name.replace('-', "_"), "--emit", "obj"])
                .arg("-o")
                .arg(&obj)
                .arg("--target")
                .arg(root.join("x86_64-palladiumos.json"))
                .args(["-Z", "unstable-options", "-C", "panic=abort", "-C", "code-model=kernel", "-C", "relocation-model=static"])
                .args(["-C", "codegen-units=1", "-C", "debuginfo=0"])
                .args(["-C", if release { "opt-level=3" } else { "opt-level=2" }])
                .args(search.iter().flat_map(|d| ["-L".to_string(), format!("dependency={}", d.display())]))
                .arg("--extern")
                .arg(format!("palladiumos={}", meta(&kernel_lib).display()))
                .arg("--extern")
                .arg(format!("noprelude:core={}", meta(&core).display()))
                .arg("--extern")
                .arg(format!("noprelude:alloc={}", meta(&alloc).display()))
                .arg("--extern")
                .arg(format!("noprelude:compiler_builtins={}", meta(&builtins).display()))
                .arg(&src);
            if !release {
                cmd.args(["-C", "debug-assertions=on", "-C", "overflow-checks=on"]);
            }
            let out = cmd.output().map_err(|e| format!("rustc: {e}"))?;
            if !out.status.success() {
                let _ = fs::remove_file(&obj);
                return Err(format!("module {name} didn't compile:\n{}", String::from_utf8_lossy(&out.stderr)));
            }
        }
        let mut ko = fs::read(&obj).map_err(|e| e.to_string())?;
        // (One that doesn't fit this kernel is left out; the others go in.)
        if let Err(e) = modpost(&mut ko, &symbols, build_id) {
            eprintln!("palladium-runner: module {name} left out: {e}");
            continue;
        }
        // The devices it drives (the module! macro's aliases).
        let module = name.replace('-', "_");
        if let Some(s) = Elf::parse(&ko)?.section(".palladium_alias") {
            for a in ko[s.offset..s.offset + s.size].split(|&b| b == 0).filter(|a| !a.is_empty()) {
                aliases.push_str(&format!("alias {} {module}\n", String::from_utf8_lossy(a)));
            }
        }
        files.push((format!("modules/{version}/{module}.ko"), ko));
        modules.push(module);
    }
    // modprobe's list of modules and what each needs (nothing, yet), and
    // the devices each drives (the kernel loads drivers at boot from it).
    let dep: String = modules.iter().map(|n| format!("{n}.ko:\n")).collect();
    files.push((format!("modules/{version}/modules.dep"), dep.into_bytes()));
    files.push((format!("modules/{version}/modules.alias"), aliases.into_bytes()));
    // The firmware files (firmware/ in the repository, with WHENCE).
    add_firmware(&root.join("firmware"), "firmware", &mut files);
    let cpio = work.join(format!("palladium-firmware-{version}-{id_hex}.cpio"));
    let dirs = ["modules".to_string(), format!("modules/{version}"), "firmware".to_string()];
    fs::write(&cpio, newc(&dirs, &files)).map_err(|e| e.to_string())?;
    // (Old kernels' initramfs files: not needed again.)
    if let Ok(dir) = fs::read_dir(&work) {
        let mut old: Vec<_> = dir
            .flatten()
            .filter(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                n.starts_with("palladium-firmware-") || n.starts_with("initramfs-")
            })
            .collect();
        old.sort_by_key(|e| std::cmp::Reverse(e.metadata().and_then(|m| m.modified()).ok()));
        for e in old.into_iter().skip(64) {
            let _ = fs::remove_file(e.path());
        }
    }
    Ok(Some(cpio))
}

/// The kernel's version (its Cargo.toml's): the folder in /lib/modules.
fn kernel_version(root: &Path) -> String {
    let toml = fs::read_to_string(root.join("Cargo.toml")).unwrap_or_default();
    toml.lines()
        .find_map(|l| l.trim().strip_prefix("version = \"").and_then(|v| v.strip_suffix('"')))
        .unwrap_or("0")
        .to_string()
}

fn mtime(p: &Path) -> Option<std::time::SystemTime> {
    fs::metadata(p).and_then(|m| m.modified()).ok()
}

// ---- ELF -------------------------------------------------------------------

fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes(b[o..o + 2].try_into().unwrap())
}
fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn u64_at(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}
fn cstr(b: &[u8], o: usize) -> &str {
    let end = b[o..].iter().position(|&c| c == 0).map_or(b.len(), |p| o + p);
    std::str::from_utf8(&b[o..end]).unwrap_or("")
}

struct Section {
    name: String,
    kind: u32,
    offset: usize,
    size: usize,
    link: u32,
}

struct Elf<'a> {
    data: &'a [u8],
    sections: Vec<Section>,
}

impl<'a> Elf<'a> {
    fn parse(data: &'a [u8]) -> Result<Elf<'a>, String> {
        if data.len() < 64 || &data[0..4] != b"\x7fELF" || data[4] != 2 {
            return Err("not a 64-bit ELF file".into());
        }
        let (shoff, shentsize, shnum, shstrndx) =
            (u64_at(data, 40) as usize, u16_at(data, 58) as usize, u16_at(data, 60) as usize, u16_at(data, 62) as usize);
        let raw: Vec<(u32, u32, usize, usize, u32)> = (0..shnum)
            .map(|i| {
                let o = shoff + i * shentsize;
                (u32_at(data, o), u32_at(data, o + 4), u64_at(data, o + 24) as usize, u64_at(data, o + 32) as usize, u32_at(data, o + 40))
            })
            .collect();
        let (_, _, stroff, _, _) = raw[shstrndx];
        let sections = raw
            .iter()
            .map(|&(name, kind, offset, size, link)| Section { name: cstr(data, stroff + name as usize).to_string(), kind, offset, size, link })
            .collect();
        Ok(Elf { data, sections })
    }

    fn section(&self, name: &str) -> Option<&Section> {
        self.sections.iter().find(|s| s.name == name)
    }

    fn build_id(&self) -> Option<&'a [u8]> {
        let s = self.section(".note.gnu.build-id")?;
        let d = &self.data[s.offset..s.offset + s.size];
        let (namesz, descsz) = (u32_at(d, 0) as usize, u32_at(d, 4) as usize);
        let at = 12 + namesz.div_ceil(4) * 4;
        Some(&self.data[s.offset + at..s.offset + at + descsz])
    }

    /// The defined symbols, by name (a name defined twice, at different
    /// places, is left out: it can't be told apart).
    fn symbols(&self) -> HashMap<String, Option<u64>> {
        let mut map: HashMap<String, Option<u64>> = HashMap::new();
        let Some(symtab) = self.sections.iter().find(|s| s.kind == 2) else { return map };
        let strtab = &self.sections[symtab.link as usize];
        for i in 0..symtab.size / 24 {
            let o = symtab.offset + i * 24;
            let (name, shndx, value) = (u32_at(self.data, o), u16_at(self.data, o + 6), u64_at(self.data, o + 8));
            if shndx == 0 || name == 0 {
                continue;
            }
            let name = cstr(self.data, strtab.offset + name as usize).to_string();
            let global = self.data[o + 4] >> 4 != 0;
            map.entry(name)
                .and_modify(|v| {
                    if *v != Some(value) && !global {
                        *v = None;
                    } else if global {
                        *v = Some(value);
                    }
                })
                .or_insert(Some(value));
        }
        map
    }
}

/// Symbols the kernel has under another name (src/module.rs), by the end
/// of the module's name for them.
const ALIASES: &[(&str, &str)] = &[("___rust_alloc_zeroed", "palladium_rust_alloc_zeroed")];

/// Resolve module object `ko`'s kernel symbols to their addresses in the
/// kernel (symbols), and write the kernel's build ID into it.
fn modpost(ko: &mut [u8], symbols: &HashMap<String, Option<u64>>, build_id: &[u8]) -> Result<(), String> {
    let (symtab, strtab, build) = {
        let elf = Elf::parse(ko)?;
        if u16_at(ko, 16) != 1 {
            return Err("not a relocatable object".into());
        }
        let symtab = elf.sections.iter().find(|s| s.kind == 2).ok_or("no symbol table")?;
        let strtab = &elf.sections[symtab.link as usize];
        let build = elf.section(".palladium_build").ok_or("no .palladium_build section (no module! macro?)")?;
        ((symtab.offset, symtab.size), (strtab.offset, strtab.size), (build.offset, build.size))
    };
    if build.1 != build_id.len() {
        return Err(format!("the build ID is {} bytes, the module has room for {}", build_id.len(), build.1));
    }
    ko[build.0..build.0 + build.1].copy_from_slice(build_id);
    let mut missing = Vec::new();
    for i in 1..symtab.1 / 24 {
        let o = symtab.0 + i * 24;
        let (name, shndx) = (u32_at(ko, o), u16_at(ko, o + 6));
        if shndx != 0 || name == 0 {
            continue;
        }
        let name = cstr(&ko[strtab.0..strtab.0 + strtab.1], name as usize).to_string();
        // The compiler's own names for some of the kernel's functions,
        // which the kernel doesn't keep: given under a name of its own.
        let alias = ALIASES.iter().find(|(suffix, _)| name.ends_with(suffix)).map(|&(_, k)| k);
        let found = symbols.get(&name).or_else(|| alias.and_then(|k| symbols.get(k)));
        match found {
            Some(Some(addr)) => {
                ko[o + 6..o + 8].copy_from_slice(&0xfff1u16.to_le_bytes()); // SHN_ABS
                ko[o + 8..o + 16].copy_from_slice(&addr.to_le_bytes());
            }
            Some(None) => missing.push(format!("{name} (defined more than once)")),
            None => missing.push(name),
        }
    }
    if !missing.is_empty() {
        missing.sort();
        return Err(format!(
            "{} kernel symbol(s) not in this kernel (add what it uses to src/module.rs's EXPORTS):\n  {}",
            missing.len(),
            missing.join("\n  ")
        ));
    }
    Ok(())
}

// ---- cpio ------------------------------------------------------------------

/// The files under `dir` (recursively), as `prefix/...`.
fn add_firmware(dir: &Path, prefix: &str, files: &mut Vec<(String, Vec<u8>)>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = format!("{prefix}/{}", e.file_name().to_string_lossy());
        if e.path().is_dir() {
            add_firmware(&e.path(), &name, files);
        } else if let Ok(data) = fs::read(e.path()) {
            files.push((name, data));
        }
    }
}

/// A cpio archive ("newc", Linux's initramfs format) of `files`, with the
/// folders `dirs` first.
fn newc(dirs: &[String], files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut add = |name: &str, mode: u32, data: &[u8], ino: u32| {
        let namesize = name.len() + 1;
        out.extend_from_slice(
            format!(
                "070701{ino:08x}{mode:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{:08x}{namesize:08x}{:08x}",
                0, 0, 1, 0, data.len(), 0, 0, 0, 0, 0
            )
            .as_bytes(),
        );
        out.extend_from_slice(name.as_bytes());
        out.push(0);
        while out.len() % 4 != 0 {
            out.push(0);
        }
        out.extend_from_slice(data);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    };
    for (i, d) in dirs.iter().enumerate() {
        add(d, 0o040755, &[], i as u32 + 1);
    }
    for (i, (name, data)) in files.iter().enumerate() {
        add(name, 0o100644, data, (dirs.len() + i) as u32 + 1);
    }
    add("TRAILER!!!", 0, &[], 0);
    out
}
