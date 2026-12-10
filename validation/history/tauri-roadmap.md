# Desktop and mobile (planned)

This roadmap proposed a Tauri build for desktop and mobile. Tellegen ran in
the browser at the time and the native applications had yet to be built.

- **Cross-platform reach.** Tauri 2 builds desktop (macOS, Windows, Linux) and mobile (iOS, Android) from one Rust and web codebase. Phones and tablets get an installable app, not a tab.
- **The full nonlinear AC OPF.** At the time, the browser ran DC OPF, AC power flow,
  and the SOCWR relaxation. The planned Tauri app would run the experimental
  native nonlinear AC OPF implementation on the device after solver validation
  and approval of the licensing and distribution arrangements.
- **Offline and local.** The native app would keep case files on the device and run power flow or
  OPF in its own process.

The pieces already fit. The SvelteKit app is a static single-page app and the engine is a Rust crate, so the native build reuses both:

- `apps/desktop`: the Tauri shell. It loads the same `apps/web` build.
- `crates/tellegen-tauri`: a workspace member that holds a native `Study` and
  exposes it through `#[tauri::command]`. It would provide the approved
  transport for the engine's existing opt-in AC OPF backend.

One UI, three transports: the in-browser `Study`, the HTTP server, and the Tauri bridge, chosen at runtime. The `Study` interface is the same across all three; only the transport differs.
