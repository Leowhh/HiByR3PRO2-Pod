"""Read-only inspection helpers for firmware analysis (ELF, strings, embedded configs)."""
import re
import struct
import sys
import zlib

sys.stdout.reconfigure(encoding="utf-8", errors="replace")

PT = {0: "NULL", 1: "LOAD", 2: "DYNAMIC", 3: "INTERP", 4: "NOTE", 6: "PHDR", 7: "TLS",
      0x6474e550: "EH_FRAME", 0x6474e551: "STACK", 0x6474e552: "RELRO", 0x70000003: "REGINFO"}
ARCH = {0: "mips1", 1: "mips2", 2: "mips3", 3: "mips4", 4: "mips5", 5: "mips32r1", 6: "mips32r2",
        7: "mips64r1", 8: "mips64r2", 9: "mips32r6", 10: "mips64r6"}
FP_ABI = {0: "ANY", 1: "DOUBLE", 2: "FPXX", 3: "FP64", 4: "FP64A"}
REG_SIZE = {0: "none", 1: "32-bit", 2: "64-bit"}
DT_NEEDED, DT_HASH, DT_STRTAB, DT_SYMTAB, DT_STRSZ, DT_SYMENT, DT_SONAME, DT_RPATH, DT_RUNPATH = \
    1, 4, 5, 6, 10, 11, 14, 15, 29


def read(path):
    with open(path, "rb") as f:
        return f.read()


def cstr(buf, off):
    end = buf.find(b"\0", off)
    return buf[off:end if end >= 0 else len(buf)].decode("utf-8", "replace")


class Elf:
    def __init__(self, path):
        self.path = path
        d = self.d = read(path)
        if d[:4] != b"\x7fELF":
            sys.exit(f"{path}: not an ELF file")
        self.is64 = d[4] == 2
        self.end = "<" if d[5] == 1 else ">"
        e = self.end
        if self.is64:
            (self.type, self.machine, _, self.entry, phoff, shoff, self.flags, _, phentsize, phnum,
             shentsize, shnum, shstrndx) = struct.unpack(e + "HHIQQQIHHHHHH", d[16:52])
        else:
            (self.type, self.machine, _, self.entry, phoff, shoff, self.flags, _, phentsize, phnum,
             shentsize, shnum, shstrndx) = struct.unpack(e + "HHIIIIIHHHHHH", d[16:52])
        self.phfmt = e + ("IIQQQQQQ" if self.is64 else "IIIIIIII")
        self.ph = [struct.unpack(self.phfmt, d[phoff + i * phentsize:phoff + (i + 1) * phentsize])
                   for i in range(phnum)]
        self.sh = []
        if shnum and shoff:
            sfmt = e + ("IIQQQQIIQQ" if self.is64 else "IIIIIIIIII")
            self.sh = [struct.unpack(sfmt, d[shoff + i * shentsize:shoff + (i + 1) * shentsize])
                       for i in range(shnum)]
            st = self.sh[shstrndx]
            self.shstr = d[st[4]:st[4] + st[5]]

    def va2off(self, va):
        for p in self.ph:
            if p[0] == 1 and p[2] <= va < p[2] + p[4]:
                return p[1] + (va - p[2])
        sys.exit(f"virtual address 0x{va:x} is not in any LOAD segment")

    def dynamic(self):
        for p in self.ph:
            if p[0] == 2:
                entsz, fmt = (16, self.end + "qQ") if self.is64 else (8, self.end + "iI")
                seg = self.d[p[1]:p[1] + p[4]]
                return [struct.unpack(fmt, seg[i:i + entsz]) for i in range(0, len(seg) - entsz + 1, entsz)]
        return []

    def dynsyms(self):
        tags = self.dynamic()
        get = lambda tag: next((v for t, v in tags if t == tag), None)
        strsz, syment = get(DT_STRSZ), get(DT_SYMENT) or (24 if self.is64 else 16)
        strtab_off = self.va2off(get(DT_STRTAB))
        st = self.d[strtab_off:strtab_off + strsz]
        hash_off = self.va2off(get(DT_HASH))
        count = struct.unpack(self.end + "II", self.d[hash_off:hash_off + 8])[1]
        sym_off = self.va2off(get(DT_SYMTAB))
        symfmt = self.end + ("IBBHQQ" if self.is64 else "IIIBBH")
        syms = []
        for i in range(count):
            name, value, size, info, other, shndx = struct.unpack(symfmt, self.d[sym_off + i * syment:sym_off + (i + 1) * syment])
            if name:
                syms.append((cstr(st, name), value, size, info, shndx))
        needed = [cstr(st, v) for t, v in tags if t == DT_NEEDED]
        soname = cstr(st, get(DT_SONAME)) if get(DT_SONAME) is not None else None
        return needed, syms, get(DT_SONAME), soname


def elf(path, show_exports, show_imports, grep):
    e = Elf(path)
    d = e.d
    print(f"file:      {path}")
    print(f"class:     {'ELF64' if e.is64 else 'ELF32'} {'little' if e.end == '<' else 'big'}-endian")
    print(f"type:      {e.type} (2=EXEC 3=DYN)  machine: {e.machine}  entry: 0x{e.entry:08x}")
    fl = [f"ARCH={ARCH.get((e.flags >> 24) & 0xF, (e.flags >> 24) & 0xF)}"]
    if e.flags & 0x70000000 == 0x70000000:
        fl.append("ARCH_32R2")
    for bit, name in ((0x400, "NAN2008"), (0x1000, "FP64"), (0x20, "ABI2"), (1, "NOREORDER"),
                      (2, "PIC"), (4, "CPIC"), (0x200, "XGOT"), (0x02000000, "MICROMIPS")):
        if e.flags & bit:
            fl.append(name)
    fl.append(f"MACH=0x{(e.flags >> 16) & 0xFF:02x}")
    print(f"flags:     0x{e.flags:08x}  {' '.join(fl)}")
    for s in e.sh:
        if cstr(e.shstr, s[0]) == ".MIPS.abiflags" and s[5] >= 12:
            _, isa, isa_rev, gpr, cpr1, fp_abi, isa_ext, ases = struct.unpack("<HBBBBBBI", d[s[4]:s[4] + 12])
            print(f"abiflags:  isa={isa} (1=mips32r{isa_rev}) gpr={REG_SIZE.get(gpr, gpr)} "
                  f"cpr1={REG_SIZE.get(cpr1, cpr1)} fp_abi={FP_ABI.get(fp_abi, fp_abi)} "
                  f"isa_ext={isa_ext:#x} ases={ases:#x}")
    print("program headers:")
    for i, p in enumerate(e.ph):
        print(f"  [{i:2}] {PT.get(p[0], hex(p[0])):<8} off=0x{p[1]:08x} vaddr=0x{p[2]:08x} "
              f"filesz=0x{p[4]:x} memsz=0x{p[5]:x} flags={p[6]:#x}")
    print(f"sections ({len(e.sh)}):")
    for s in e.sh:
        name = cstr(e.shstr, s[0])
        if name:
            print(f"  {name:<22} addr=0x{s[3]:08x} off=0x{s[4]:08x} size=0x{s[5]:x}")
    if not e.dynamic():
        return
    needed, syms, _, soname = e.dynsyms()
    print("NEEDED:")
    for n in needed:
        print(f"  {n}")
    if soname is not None:
        print(f"SONAME:    {soname}")
    exports = [s for s in syms if s[4] != 0]
    imports = [s for s in syms if s[4] == 0]
    print(f"dynamic symbols: {len(exports)} defined, {len(imports)} undefined")
    pat = re.compile(grep) if grep else None
    if show_exports:
        for nm, value, size, info, _ in exports:
            if pat and not pat.search(nm):
                continue
            print(f"  EXP bind={info >> 4} type={info & 0xf} 0x{value:08x} size={size:<6} {nm}")
    if show_imports:
        for nm, value, size, info, _ in imports:
            if pat and not pat.search(nm):
                continue
            print(f"  IMP {nm}")


def strings(path, minimum, grep, base, limit):
    d = read(path)
    pat = re.compile(grep) if grep else None
    n = 0
    for m in re.finditer(rb"[\x20-\x7e]{%d,}" % minimum, d):
        s = m.group().decode("ascii")
        if pat and not pat.search(s):
            continue
        print(f"{base + m.start():#010x}  {s}")
        n += 1
        if n >= limit:
            print("... (limit reached)")
            break


def ikconfig(path, out):
    d = read(path)
    start = d.find(b"IKCFG_ST")
    if start < 0:
        print("no embedded kernel config (IKCFG_ST not found)")
        return
    try:
        cfg = zlib.decompressobj(31).decompress(d[start + 8:])
    except zlib.error as exc:
        sys.exit(f"config decompression failed: {exc}")
    with open(out, "wb") as f:
        f.write(cfg)
    print(f"kernel config written: {out} ({len(cfg)} bytes, {cfg.count(b'CONFIG_')} CONFIG_ mentions)")


def squashfs(path):
    d = read(path)[:96]
    if d[:4] != b"hsqs":
        sys.exit("not a squashfs image")
    (magic, inodes, mkfs, bsize, frags, comp, blog, flags, noids, major, minor, root, used, idtab,
     xtab, itab, dtab, ftab, etab) = struct.unpack("<IIIIIHHHHHHQQQQQQQQ", d)
    print(f"inodes={inodes} block_size={bsize} compression id={comp} block_log={blog} flags={flags:#x}")
    print(f"version={major}.{minor} bytes_used={used} ({used / 1048576:.2f} MiB) fragments={frags}")
    print(f"inode_table=0x{itab:x} directory_table=0x{dtab:x} fragment_table=0x{ftab:x} "
          f"export_table=0x{etab:x} xattr_table=0x{xtab:x}")


MAGIC = [(b"\x1f\x8b\x08", "gzip"), (b"\xfd7zXZ\x00", "xz"), (b"\x5d\x00\x00", "lzma-alone"),
         (b"\x04\x22\x4d\x18", "lz4-frame"), (b"\x89LZO\x00\r\n\x1a\n", "lzo"),
         (b"BZh", "bzip2"), (b"\x28\xb5\x2f\xfd", "zstd"), (b"\x27\x05\x19\x56", "uimage"),
         (b"\xd0\x0d\xfe\xed", "fdt"), (b"hsqs", "squashfs")]


def magic(path, skip, per_type):
    d = read(path)
    total = 0
    for sig, name in MAGIC:
        pos, hits = skip - 1, []
        while len(hits) < per_type:
            pos = d.find(sig, pos + 1)
            if pos < 0:
                break
            hits.append(pos)
        for hit in hits:
            print(f"{hit:#010x}  {name}")
        total += len(hits)
    if not total:
        print("no known signatures found")


def prop_text(val):
    if val and val[-1] == 0 and all(c in (0, 9, 10, 13) or 32 <= c < 127 for c in val):
        return ", ".join(f'"{s.decode()}"' for s in val.rstrip(b"\0").split(b"\0") if s)
    if val and len(val) % 4 == 0:
        return "<" + " ".join(f"{v:#x}" for v in struct.unpack(">%dI" % (len(val) // 4), val)) + ">"
    return "[" + val.hex() + "]"


def fdt(data):
    if len(data) < 40 or struct.unpack(">I", data[:4])[0] != 0xD00DFEED:
        sys.exit("not a DTB")
    _, total, off_struct, off_strings = struct.unpack(">4I", data[:16])
    pos, depth = off_struct, 0
    while True:
        token = struct.unpack(">I", data[pos:pos + 4])[0]
        pos += 4
        if token == 1:
            end = data.index(b"\0", pos)
            print("  " * depth + data[pos:end].decode() + " {")
            pos, depth = (end + 1 + 3) & ~3, depth + 1
        elif token == 2:
            depth -= 1
            print("  " * depth + "};")
        elif token == 3:
            plen, nameoff = struct.unpack(">II", data[pos:pos + 8])
            val = data[pos + 8:pos + 8 + plen]
            pos = (pos + 8 + plen + 3) & ~3
            name = data[off_strings + nameoff:data.index(b"\0", off_strings + nameoff)].decode()
            print("  " * depth + f"{name} = {prop_text(val)};")
        elif token == 4:
            continue
        elif token == 9:
            return total
        else:
            sys.exit(f"bad FDT token {token:#x} at {pos - 4:#x}")


def iso(path, show):
    d = read(path)
    sector = 2048

    def u32le(buf, off):
        return struct.unpack_from("<I", buf, off)[0]

    def walk(record, wide, out):
        extent, size = u32le(record, 2), u32le(record, 10)
        data, pos = d[extent * sector:extent * sector + size], 0
        while pos + 34 <= len(data):
            length = data[pos]
            if length == 0:
                pos = (pos // sector + 1) * sector
                continue
            rec = data[pos:pos + length]
            pos += length
            name_len = rec[32]
            raw = rec[33:33 + name_len]
            if raw in (b"\0", b"\1"):
                continue
            name = raw.decode("utf-16-be") if wide else raw.decode("ascii", "replace").split(";")[0]
            su = rec[33 + name_len + (1 - name_len % 2):length]
            sigs = set()
            while len(su) >= 4 and su[2] >= 4:
                sigs.add(su[:2].decode("ascii", "replace"))
                su = su[su[2]:]
            is_dir = bool(rec[25] & 2)
            out.append(("%08x" % u32le(rec, 2), "d" if is_dir else "f", "%d" % u32le(rec, 10), name, " ".join(sorted(sigs))))
            if is_dir:
                walk(rec, wide, out)
        return out

    def text(buf, wide):
        return (buf.decode("utf-16-be") if wide else buf.decode("ascii", "replace")).rstrip("\x00").strip()

    lba, descs = 16, []
    while d[lba * sector + 1:lba * sector + 6] == b"CD001":
        kind = d[lba * sector]
        if kind in (1, 2):
            descs.append((kind, d[lba * sector:(lba + 1) * sector]))
        if kind == 255:
            break
        lba += 1
    for kind, desc in descs:
        wide = kind == 2 and desc[88:90] == b"%/"
        print(f"{'SVD' if kind == 2 else 'PVD'}: system_id={text(desc[8:40], wide)!r} "
              f"volume_id={text(desc[40:72], wide)!r} escape={desc[88:91]!r} joliet={'yes' if wide else 'no'}")
        entries = walk(desc[156:190], wide, [])
        sigs = sorted({s for e in entries for s in e[4].split()})
        print(f"     entries={len(entries)} system_use_signatures={sigs or 'none'}")
        for e in entries:
            if show:
                print(f"     {e[0]} {e[1]} {e[2]:>9} {e[3]}  [{e[4]}]")
    if not descs:
        print("no ISO 9660 volume descriptors")


def gunzip(path, offset, out):
    with open(path, "rb") as f:
        f.seek(offset)
        data = zlib.decompressobj(31).decompress(f.read())
    with open(out, "wb") as f:
        f.write(data)
    print(f"decompressed {len(data)} bytes -> {out}")


def main():
    if len(sys.argv) < 2:
        sys.exit("usage: fwtool.py elf|strings|ikconfig|squashfs|magic|gunzip ...")
    cmd, args = sys.argv[1], sys.argv[2:]
    if cmd == "elf":
        flags = [a for a in args[1:] if a.startswith("--")]
        elf(args[0], "--exports" in flags, "--imports" in flags, next((a[7:] for a in flags if a.startswith("--grep=")), None))
    elif cmd == "strings":
        path, minimum = args[0], int(args[1])
        grep, base, limit = None, 0, 100000
        for i, a in enumerate(args[2:]):
            if a == "--grep":
                grep = args[3 + i]
            elif a == "--base":
                base = int(args[3 + i], 0)
            elif a == "--limit":
                limit = int(args[3 + i])
        strings(path, minimum, grep, base, limit)
    elif cmd == "ikconfig":
        ikconfig(args[0], args[1])
    elif cmd == "squashfs":
        squashfs(args[0])
    elif cmd == "magic":
        magic(args[0], int(args[1], 0) if len(args) > 1 else 0, int(args[2]) if len(args) > 2 else 5)
    elif cmd == "gunzip":
        gunzip(args[0], int(args[1], 0), args[2])
    elif cmd == "fdt":
        d = read(args[0])
        start = int(args[1], 0)
        size = fdt(d[start:])
        with open(args[2], "wb") as f:
            f.write(d[start:start + size])
        print(f"# dtb: {size} bytes -> {args[2]}")
    elif cmd == "iso":
        iso(args[0], "--list" in args)


if __name__ == "__main__":
    main()
