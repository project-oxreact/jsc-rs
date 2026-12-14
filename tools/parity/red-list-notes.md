## Additional comparisons

* The five double-precision CLI cases in `tests/ftl/double_cli.rs` run through
  `tests/ftl_cli.rs` with `NATIVE_JSC` and `RUST_SHELL`.
* The module syntax comparisons use `NATIVE_JSC` and the pinned `WEBKIT_SOURCE`.
* Run `tools/parity/clients.sh` to compare all C clients with a timeout per process.
  It needs the public and private headers under `WEBKIT_RELEASE/JavaScriptCore`.
* The Proxy corpus in `tests/finish_05_proxy_coercion.rs` checks trap ordering,
  throwing hooks and revoked proxies against the native shell.
* This gate covers a small selection of programs. Test262, JSC stress tests,
  architecture support and performance require independent runs.
