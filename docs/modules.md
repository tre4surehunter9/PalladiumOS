# Kernel Modules

[Back to the README](../README.md)

## Kernel Modules
PalladiumOS can add code to the running kernel and take it away again, as Linux does with loadable modules. The first module is the XFS filesystem: `xfs.ko`.

```sh
lsmod                    # what's loaded (/proc/modules)
modprobe xfs             # load a module by name
insmod /lib/modules/0.8.0/xfs.ko   # ...or from a file
rmmod xfs                # unload it (not while a disk is mounted with it)
mount -t xfs /dev/vdd /mnt   # loads xfs.ko on its own if it isn't loaded
```

Only root can load or unload modules. `/proc/filesystems` lists `xfs` while its module is loaded, and `dmesg` shows each module as it's loaded and unloaded.

### Where modules come from
The modules are in the **initramfs**, a cpio archive (Linux's initramfs format) that the bootloader loads into memory with the kernel. PalladiumOS mounts it read-only at `/lib/modules`: `/lib/modules/VERSION/NAME.ko`, with `modules.dep` for `modprobe`. The runner (`tools/runner`) makes it for each kernel it boots or writes to a disk image, so `cargo run`, `cargo test` and the release images all include the modules built for that kernel.

### How a module is built
A module is a Rust crate in `modules/NAME/src/lib.rs`, built against the kernel's own library crate: it uses the kernel's types and functions directly (XFS hands the kernel a `Box<dyn FileSystem>`). It declares itself with the `module!` macro (its name, description, license, and `init` and `exit` functions); its `init` registers what it adds (`mounts::register_filesystem`) and its `exit` takes it away.

As on Linux, there's no stable interface between kernel builds: a module only loads into the exact kernel it was built for. The runner builds each module for each kernel:
1. `rustc` compiles the crate into one relocatable object, against exactly the library crates that kernel was linked from (found through cargo's fingerprints).
2. **modpost** looks up every kernel function and value the module uses in that kernel's ELF file and writes their addresses into the object, then writes the kernel's build ID (a SHA-1 the linker makes, `--build-id`) into the module's `.palladium_build` section. A module that uses something the kernel doesn't have fails here, at build time, with the names it's missing.
3. The kernel checks the build ID when loading. A module for another kernel is refused.

Functions the kernel itself never calls would be dropped by the linker, so the ones modules need are listed in `src/module.rs`'s `EXPORTS` (Linux's `EXPORT_SYMBOL`).

### What the kernel does when loading one
`src/module.rs` reads the object's sections and places them in the **module area**, 512 MiB just above the kernel (`0xffffffffa0000000`, as on Linux). That's inside the top-level page table entry every address space shares, and close enough to the kernel for its code model. Then it applies the relocations (absolute, PC-relative and GOT-relative ones). Code becomes read-only and executable; data becomes non-executable. Finally it calls the module's `init`. Unloading calls `exit`, forgets whatever the module registered, unmaps its pages on every CPU core, and frees its memory. A module whose filesystem is still mounted can't be unloaded (`EBUSY`).

The system calls are Linux's: `init_module`, `finit_module` and `delete_module`, so BusyBox's `insmod`, `rmmod`, `lsmod` and `modprobe` work unchanged.
