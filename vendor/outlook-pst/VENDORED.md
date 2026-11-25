# Vendored: outlook-pst and compressed-rtf

This directory and `../compressed-rtf/` hold a patched copy of two crates from
[`microsoft/outlook-pst-rs`](https://github.com/microsoft/outlook-pst-rs), both
MIT-licensed (`LICENSE`, copyright Microsoft Corporation, is kept unchanged in
each directory). Decision: D25 in `docs/05-risks-and-decisions.md`; reason for
using the crates at all: D24.

| Crate | Upstream path | Version in the manifest |
|---|---|---|
| `outlook-pst` | `crates/pst` | 1.2.0 |
| `compressed-rtf` | `crates/compressed-rtf` | 1.0.1 |

## Base

Upstream `main` at commit `cfb721daee538acc50d2bad6faac5ce724f6037d`
("Pin GitHub Actions to full-length commit SHAs (#64)", 2026-09-14). The crate manifests on that commit read versions 1.2.0 and 1.0.1.

## Applied pull requests

All are open upstream on 2026-11-21. Links are
`https://github.com/microsoft/outlook-pst-rs/pull/<number>`; the commit is the
head of the pull request as applied.

| PR | Head commit | Subject of the head commit |
|---|---|---|
| [#61](https://github.com/microsoft/outlook-pst-rs/pull/61) | `5f59edad9cc3b3ae3825a59050951f6afa0314de` | Match existing error format (`compressed-rtf`: no panic on malformed RTF) |
| [#65](https://github.com/microsoft/outlook-pst-rs/pull/65) | `f1aaa511449a4fe9d5abbd2c36e3b726acfd104c` | Read embedded-message attachments that omit `PidTagAttachMethod` and `PidTagAttachDataObject` |
| [#78](https://github.com/microsoft/outlook-pst-rs/pull/78) | `dc4a350f5e1f9d5ee4cbbbf71b24e55291a104ed` | Read PST files with a stale `cFree` or no message sub-node tree |
| [#86](https://github.com/microsoft/outlook-pst-rs/pull/86) | `e8f44a6e11ec706faf645bc57b08af6f03157426` | Accept `PtypObject` (0x000D) in `PropertyType::try_from` |
| [#87](https://github.com/microsoft/outlook-pst-rs/pull/87) | `6dd2be6f1748c5e2c991a12fe59ae2ea4b8aaa0d` | Read every BTH record and report the ones that do not parse |
| [#88](https://github.com/microsoft/outlook-pst-rs/pull/88) | `a84ff750c35f259cf916c48f683993b96872cfab` | Look up an embedded message in the attachment's own sub-nodes (merged by hand with #65, which touches the same lines) |
| [#90](https://github.com/microsoft/outlook-pst-rs/pull/90) | `db289ca218c48f3ae3d8515215d2752b095dfddf` | Read an HNID of 0 as the empty value of the property's type |
| [#94](https://github.com/microsoft/outlook-pst-rs/pull/94) | `58f1409a3183237244b82d51b27931071f4ad0cf` | Skip only the padding after each name in `stream_string` |
| [#95](https://github.com/microsoft/outlook-pst-rs/pull/95) | `9773d70570b70b0decacb33e1ab58b1d362796ce` | Use the afByValue and afStorage errors for those attachment methods |

Not applied: #63, which fixes the same `cFree` problem as #78 and conflicts
with it.

The patched tree used to produce this copy was the spike's working tree
(`main` plus the merges above); the spike results are in the PST section of
`docs/02-architecture.md`.

## Local changes

Limited to the pull requests above, plus build metadata only:

- Each `Cargo.toml` writes out the fields the upstream manifest inherited from
  the upstream workspace (`authors`, `edition`, `license`, dependency
  versions), so the crate builds outside that workspace. Dependency versions
  are unchanged. `outlook-pst` also drops its `[dev-dependencies]`, which only
  serve the upstream examples, and sets `autoexamples = false`.
- Not copied: upstream `examples/` (except `Empty.pst`, the empty store that the
  unit tests open), upstream GitHub configuration, `SECURITY.md`,
  `CODE_OF_CONDUCT.md`, `SUPPORT.md`, `release-plz.toml`, and the test file
  `submessage.pst` added by #65 (its provenance is not stated).

No source file has been changed for any other reason. Do not edit the vendored
sources for our own needs; send the change upstream, or record a decision that
adds it to this list.

## Lints and workspace

The root `Cargo.toml` lists `vendor` in `exclude`, so the vendored crates are not
workspace members: `cargo clippy --workspace -- -D warnings` and the
`unwrap`/`expect` denials do not apply to code we do not own. Nothing in the
portable core may depend on these crates (invariant 3); PST import is native-only
(D24). Until the import crate exists, `spikes/pst-library` builds against them,
which shows that they compile.

To run their own tests:

```bash
cargo test --manifest-path vendor/outlook-pst/Cargo.toml
cargo test --manifest-path vendor/compressed-rtf/Cargo.toml
```

## Re-syncing when upstream releases

1. Clone `microsoft/outlook-pst-rs` and check out the release tag or commit.
2. For each pull request in the table, check whether the release contains it
   (`git log` for the head commit or its subject). Drop the rows that are in.
3. If pull requests remain, merge their heads onto the new base in the clone.
4. Replace `src/`, `README.md` and `CHANGELOG.md` in both crates with the
   clone's `crates/pst` and `crates/compressed-rtf` content; keep our
   `Cargo.toml` files, update their version fields, and update `LICENSE` if it
   changed.
5. Update the base commit and the table above, run
   `cargo test --manifest-path` for both crates, then `scripts/ci.sh` and the
   spike against a real file.
6. When every pull request is in a release, delete `vendor/` and depend on the
   published crates by exact version (`=x.y.z`); record that in the decision
   log.

## Notices

Releases must ship the MIT notice of both crates in the third-party notices
file (P2 item in `docs/03-roadmap.md`, see also D19).
