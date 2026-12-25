# Rust dependency license review

## Native request loading

The response decoder uses the existing locked `serde_json` 1.0.157 with
the `raw_value` and `preserve_order` features. The native staging process
already includes the package in the license manifest.

`openbot-native` now uses the existing locked `libc` 0.2.191 on Unix and
`windows-sys` 0.61.2 on Windows. The change adds no new package versions.
The native staging process includes their license files in the manifest.

## Scope

Reviewed the Cargo workspace for the five shipped artifacts: `openbot-native`,
`openbot-db-check`, `openbot-agent-data` and two programs that `openbot-store-read`
replaced later. `openbot-stores` and `openbot-store-read` add no third-party package.
`cargo metadata` resolved 55 third-party crates for all targets. A normal-edge
`cargo tree` resolves 27 runtime crates on macOS, 26 on Windows and 27 on
Linux. Build-only and other-target crates are included in the shipped license
manifest as well, which is over-inclusive but safe.

## Result

All resolved licenses are permissive. No GPL, AGPL, SSPL or copyleft license is
selected. The runtime distribution is:

| License expression | Crates |
| --- | --- |
| `MIT OR Apache-2.0` | 17 |
| `MIT` | 3 |
| `MIT/Apache-2.0` | 2 |
| `BSD-2-Clause OR Apache-2.0 OR MIT` | 1 |
| `Unlicense OR MIT` | 1 |
| `Apache-2.0 AND ISC` | 1 |
| `(MIT OR Apache-2.0) AND Unicode-3.0` | 1 |
| `ISC` | 1 |

The remaining crates that are not in the runtime tree use the same permissive
families, plus `MIT OR Apache-2.0 OR LGPL-2.1-or-later` for `r-efi` and
`Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` for `wasi`. Both are
other-target crates and have permissive alternatives, so no LGPL obligation is
selected.

## Special cases

- `ring` is `Apache-2.0 AND ISC`. Its `LICENSE`, `LICENSE-other-bits`,
  `LICENSE-BoringSSL` and the two `once_cell` polyfill licenses ship with the
  app. It can be linked into a PolyForm Noncommercial application because its
  terms only require retaining notices.
- `libsqlite3-sys` is MIT. With the `bundled` feature it compiles SQLite from
  the public domain amalgamation; there is no additional copyleft term.
- `unicode-ident` includes Unicode-3.0, a permissive license that requires the
  notice. Its license text ships with the app.
- `memchr` uses `Unlicense OR MIT`, and `untrusted` uses ISC. Both notices ship.
- All `MIT OR Apache-2.0` crates ship both texts, so the dual license choice is
  left to the reader.

## Packaging

`bun run native:stage` copies each crate's `LICENSE*` and `NOTICE*` files into
`build/native/<platform>-<arch>/licenses/`, writes a `manifest.json` with the
crate name, version, declared license and copied files, and adds a short
`README.txt`. `electron-builder.yml` copies this tree to
`<resources>/native/<platform>-<arch>/licenses/`. `NOTICE` points to the
manifest and repeats the `ring` attribution.

## Addendum, 2026-12-09: `openbot-slack` HTTP client

`openbot-slack` now links `ureq` 3.6.0 (MIT OR Apache-2.0) for the Slack Web
API call. Its TLS stack is `rustls` 0.23.48 (Apache-2.0 OR ISC OR MIT) over
`aws-lc-rs` 1.19.0 (ISC AND (Apache-2.0 OR ISC)), `rustls-webpki` 0.103.17
(ISC) and `webpki-roots` 1.0.12 (CDLA-Permissive-2.0). The remaining new
crates (`http`, `httparse`, `percent-encoding`, `flate2`, `miniz_oxide`,
`crc32fast`, `indexmap`, `bytes`, `log`) use the same permissive families
listed above. `serde_json` gained its `preserve_order` feature (`indexmap`,
MIT OR Apache-2.0). No copyleft term is selected. The staged license manifest
copies each crate's license texts, as above. A lawyer should confirm this
addendum with the rest of the bundle before release.

## Conclusion

No incompatible dependency was found for the PolyForm Noncommercial 1.0.0
license. This is a source review, not legal advice. A lawyer should confirm the
final notice bundle before the first release that ships the Rust binaries.
