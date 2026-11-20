# Vendored OxideSpice SPICE protocol crates

These crates are copied verbatim from [AnalyseDeCircuit/OxideSpice](https://github.com/AnalyseDeCircuit/OxideSpice)
tag `v0.1.1` (Apache-2.0, license text in each crate's `LICENSE`).

| Crate | Upstream path | Local change |
| --- | --- | --- |
| `oxide-spice-protocol` | `crates/oxide-spice-protocol` | `Cargo.toml` rewritten for this workspace |
| `oxide-spice-helper-protocol` | `crates/oxide-spice-helper-protocol` | `Cargo.toml` rewritten; dependency points at the vendored sibling |

`src/` is unmodified. The crates are vendored instead of declared as a git dependency because
`cargo` cannot fetch `github.com` in every build environment, and `v0.1.1` is not published to a
registry. When OxideSpice publishes these crates, replace the path dependencies with the registry
version and delete this directory.
