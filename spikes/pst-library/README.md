# PST library spike (Q1)

Throwaway binary that answers Q1 in `docs/05-risks-and-decisions.md`. It has its own Cargo workspace, so it is not part of the main workspace, `scripts/ci.sh` or the licence check. Findings are recorded in D24 and in the PST import section of `docs/02-architecture.md`.

It opens a PST file with the `outlook-pst` crate, walks every folder from the root folder, opens every message with its attachments, and prints:

- the file size, header version and format (ANSI or Unicode), and the time to open the file and to walk it;
- the folder tree with, per folder, the contents-table rows, the `PidTagContentCount` property, and the messages opened and failed;
- counts of message classes, subject encodings (`PtypString8` and its code page, `PtypUnicode`, non-ASCII, Vietnamese letters, replacement characters, likely mojibake), transport headers, plain-text, HTML and compressed-RTF bodies (and whether they decode), attachments by method and size;
- error classes with digits removed.

It never prints subjects, addresses or bodies. Folder names are printed as an 8-digit hash unless `--names` is given, which is meant for synthetic or public files only.

```bash
cargo run --release -- [--names] [--sample N] path/to/file.pst
```

`--sample N` fully parses at most N messages per folder. Peak memory was measured with `/usr/bin/time -l`.

## Patched variant

Release 1.2.0 of `outlook-pst` fails on files that other readers open (see D24). The spike builds against the patched copies of both crates in `vendor/` (D25). Which upstream pull requests they carry, and how to re-sync, is in `vendor/outlook-pst/VENDORED.md`.

## Comparison with libpff

`libpff` is not in Homebrew; it was built from the official release tarball (`./configure --disable-python && make`) outside the repository. Per-folder counts were taken from `pffexport -q -f all -m items` by counting the item directories in each exported folder, and the export was deleted right after counting.
