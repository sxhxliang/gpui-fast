# GPUI compatibility crates

GPUI Kit 0.10 can select the `gpui-fast` backend. The local `gpui-fast`,
`gpui-fast-platform` and `gpui-fast-web` facades carry version `0.1.17` and
re-export this checkout's upstream-named crates. An application enables the
Kit feature and patches those packages:

```toml
[dependencies]
gpui-kit = { version = "0.10.0", features = ["gpui-fast"] }

[patch.crates-io]
gpui-fast = { path = "/path/to/gpui-fast/compat/gpui-fast" }
gpui-fast-platform = { path = "/path/to/gpui-fast/compat/gpui-fast-platform" }
gpui-fast-web = { path = "/path/to/gpui-fast/compat/gpui-fast-web" }
```

`native-glass` is disabled by default. Enable it on the platform facade to
turn on GPUI's native glass composition, including the core API and macOS
Metal renderer support:

```toml
[dependencies]
gpui-fast-platform = { version = "0.1.17", features = ["native-glass"] }
```

The older snapshot facades remain useful for consumers such as updaters and
tray integrations. [GPUI Kit](https://github.com/longbridge/gpui-kit) also depends on GPUI through the
`gpui-pre-*` snapshots on crates.io, and Cargo's `[patch]` only replaces a
package with one of the same name and a version that meets the requirement.
The crates here carry exactly those names and the version GPUI Kit pins, and
each re-exports this repository's crate of the same library name
(`pub use gpui_fast::*`), so an application on GPUI Kit, from crates.io or git
alike, runs on gpui-fast with:

```toml
[patch.crates-io]
gpui-pre = { git = "https://github.com/longbridge/gpui-fast" }
gpui-pre-platform = { git = "https://github.com/longbridge/gpui-fast" }
gpui-pre-macros = { git = "https://github.com/longbridge/gpui-fast" }
gpui-pre-sum-tree = { git = "https://github.com/longbridge/gpui-fast" }
# and gpui-pre-web / gpui-pre-reqwest-client when the graph has them
```

The facades forward the backend features used by GPUI Kit and legacy
consumers. Nothing else lives here: gpui-fast's own crates keep upstream's
names and versions.

Two things to keep in mind:

- The version is the snapshot GPUI Kit pins, `=0.3.12` today. When GPUI Kit
  moves to a newer `gpui-pre`, move every crate here with it; until then Cargo
  warns that the patch was not used and keeps the snapshot.
- GPUI Fast's macros emit `gpui::` paths. A crate that depends on GPUI Kit
  alone can alias it at its root: `extern crate gpui_kit as gpui;`. With a
  direct GPUI dependency and `use gpui_kit::*`, explicitly import
  `use ::gpui;` in modules that invoke action macros to disambiguate Kit's
  `gpui` alias.
