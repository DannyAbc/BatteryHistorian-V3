# BH-Restructure (bhistorian)

[中文说明](README.md)

BH-Restructure is a local battery and background-behavior analyzer for Android `bugreport` files. It reimplements the core parsing and interactive timeline experience of Battery Historian in Rust, and adds modern power-drain analysis views and newer background metrics for Android 12 and above.

Everything runs on your own machine — logs are never uploaded to any server. The output is a **single self-contained HTML file** with all charts, scripts, styles, and data embedded. Double-click it in a modern browser, or send it to a colleague who has nothing installed.

- **License**: Apache License 2.0 (see [LICENSE](LICENSE) and third-party notices in [NOTICE](NOTICE)).
- **Privacy note**: Generated reports, like raw bugreports, can contain device models, package names, and wakelock names. Review and scrub them according to your team's policy before sharing externally.

## Highlights

- **Built for modern Android, with the classic BH timeline kept**
  Alongside Battery History lanes and system/app statistics, it parses newer Android metrics such as aggregated wakelocks (`AWL`), CPU frequency residency (`CTF`), foreground services (`FGS`), Wi-Fi multicast locks (`WMCT`), job completion diagnostics (`JBC`), and job-pair matching. The primary target is Android 12–16 (`checkin vers` 35/36; `vers` is the BatteryStats checkin format number, not the Android API level).

- **Find real discharge windows, not just cumulative totals**
  Uses coulomb-counter (`Bcc`) readings to split a log into discharge windows and plots them on a time-proportional overview. Click any window to inspect its drain curve, screen-on intervals, and the wakelock, Job, and wakeup-reason activity that happened inside it.

- **Measured, estimated, and vendor-reported numbers stay separate**
  Per-app mAh from Android's `power_profile` is a model estimate, coulomb-counter deltas are device readings, and OEM private logs are vendor-reported. The report labels each source clearly and never sums them or spreads cumulative "since last charge" mAh into short windows. Missing data is shown as unavailable with a reason, never silently filled with `0`.

- **Familiar interactive Battery Historian timeline**
  Battery History lanes, Battery Level overlay, pan/zoom, `Restrict domain` presets, `Show bars`, `Choose an application` filtering, and Overlay Rate-of-Change (RoC) views — all rendered in the report's timezone and usable offline.

- **Bilingual UI (Chinese / English) and self-contained HTML**
  Reports open in Chinese by default with a fixed `中文 / EN` switch in the bottom-right corner. Raw timeline controls and audit field names stay in English for easy cross-checking against logs and source code.

- **Vendor-specific power data via an optional sidecar**
  A separate helper binary, `bh-vendor-convert`, probes input files for known OEM power-log formats (currently Xiaomi MCA charge archives out of the box). On a match, a dedicated `Vendor` tab appears; if nothing matches or conversion fails, the main report is still produced normally. You can also ingest your own sidecar JSON conforming to the `vendor-extension/v1` schema.

## Screenshots (Huawei NOH-AN00 real-device capture)

These screenshots come from a roughly 6-hour-48-minute observation window on Android 12 (BatteryStats v35). The first set of UI labels is shown in English mode where applicable; raw controls are shared across languages.

1. **Summary: device and battery overview**
   Device, ROM, battery, memory, and storage grouped together; system health status, vendor hints, and BatteryStats learned capacity are labeled separately.
   ![Device and battery summary](docs/images/01-summary-device-battery.png)

2. **Power Insights: multi-window drain overview**
   Proportional bars at the top represent discharge windows; `#k` labels match the cards below. Each collapsed card shows its time range, mAh drop, SOC change, and screen-on ratio.
   ![Discharge overview and window cards](docs/images/02-power-overview.png)

3. **Expanded window: curves, attribution, and context**
   Expand a card to see the cumulative drain curve (red bars mark screen-on time), top app activity inside the window, and top 5 wakelock and wakeup-reason context.
   ![Expanded power window card](docs/images/03-power-card-expanded.png)

4. **Timeline: Battery Historian-style interactive timeline**
   Lanes, battery level overlay, zoom/pan, `Restrict domain` presets, `Show bars`, app selection, and RoC overlays work entirely offline.
   ![Interactive timeline](docs/images/04-timeline.png)

5. **Wakelock, multicast, and other focused panels**
   Top-10 AWL views align bar charts with detail tables, alongside Jobs/FGS, anomaly signals, and CPU frequency panels. Signals are threshold comparisons, not automatic root-cause verdicts.
   ![Wakelock and multicast panels](docs/images/05-awl.png)

6. **English UI mode**
   Navigation, headings, buttons, table headers, and chart labels switch to English.
   ![English report UI](docs/images/06-power-en.png)

## Download and run

Prebuilt binaries are currently published for **Windows 10 / 11 x64** only. Download `bhistorian-v0.1.0-preview-win-x64.zip` for tag `v0.1.0-preview` from the GitHub Releases page (with its `.sha256` checksum). No Rust, Python, Node, or VC++ redistributable installation is needed.

The zip contains:
- `bhistorian.exe` — main CLI and local web server
- `bh-vendor-convert.exe` — optional vendor power-log converter (keep next to `bhistorian.exe`)
- `bh-web.bat` — double-click to start the web UI
- `bh-report.bat` — drag-and-drop one-click report script
- `README.txt`, `BUILD-INFO.json`, `SHA256SUMS.txt`, `LICENSE`, and `NOTICE`

For macOS and Linux, build from source (takes a few minutes on a normal machine).

## Usage

### 1. Local web UI (easiest)

On Windows, double-click `bh-web.bat`, or run the binary directly on any platform:

```bash
bhistorian serve --port 9999
# On headless servers or over SSH:
bhistorian serve --port 9999 --no-open
```

- A browser tab opens automatically. If it doesn't, copy the full URL printed in the terminal, **including `?t=...`**. The token prevents other local web pages from silently calling your server — don't share it publicly.
- Drop a bugreport `.zip` or `.txt` and click start. Device model, OS version, and report timezone are read from the log automatically.
- A progress tab opens and redirects to the finished report. Reports are also saved to disk and remain viewable after the server stops.
- Use `--port 9998` (or `--port 0` for an auto-assigned free port) if the default port is busy. Stop the server with `Ctrl+C` or by closing the console window.
- The web form focuses on uploading the main log (plus optional vendor-log detection). Power Monitor files, kernel traces, and extra snapshots are currently supplied via the CLI `report` flags below.

### 2. Drag-and-drop one-click report (Windows)

Drop a `.zip` or `.txt` file onto `bh-report.bat` (in a source checkout: `tools/bh-report.cmd`). The report opens in your default browser when ready, saved under `bh-reports\<name>-<timestamp>\html\report.html` next to the script.

### 3. Command line (automation and optional overlays)

```bash
# One-step enhanced report; does not open a browser unless --open is passed
bhistorian report --input /path/to/bugreport.zip --out /path/to/out --open

# Monsoon Power Monitor overlay (plain-text log, zip not supported)
bhistorian report --input bugreport.zip --out out-pm --power-monitor-input power_monitor.txt

# Kernel ftrace overlay (both flags required together)
bhistorian report --input bugreport.zip --out out-kt \
  --kernel-trace-input trace --kernel-device hammerhead

# Multi-snapshot per-app delta: main input is snapshot #1, pass at least one more
# from the same device and the same boot session
bhistorian report --input boot1.zip --out out-multi --power-snapshot boot2.zip

# Help for all 29 subcommands
bhistorian --help
bhistorian help report
```

Good to know:
- `--input` for `report` and `analyze` also accepts an unpacked bugreport directory.
- Optional Power Monitor, kernel trace, and multi-snapshot inputs are strictly validated for format, device, and boot identity. If validation fails, export stops with an error rather than silently producing a report with missing overlays.
- To re-export or query the same log multiple times, use the two-step `analyze` + `export` flow: `analyze` seals an immutable case directory, and `export` renders from it. Pass `--ui-v2` for the enhanced report (omit it for the frozen classic v1 layout):

  ```bash
  bhistorian analyze --input bugreport.zip --output ./case1
  bhistorian export --case ./case1 --format html --out ./html1 \
    --ui-v2 --history-input bugreport.zip --open
  ```

- Other useful CLI subcommands include `query` (timeline viewport queries), `validate` (case integrity check), `evidence` (look up backing records), `diff` (compare two sealed cases), `power-use` (per-app estimated mAh since last charge), `power-window` (multi-snapshot deltas), and `ai-context` (a bounded JSON summary sized for LLM prompts).
- `--timezone` on `report`/`export` is passed only to the vendor converter. Timeline and report times always follow the timezone recorded in the log, with an explicit label if it falls back to UTC.

## Build from source (including macOS)

Requires **Rust 1.90+** (install via [rustup](https://rustup.rs/)) and a native C linker. Dependencies are pure Rust — no OpenSSL, DuckDB, or C++ toolchain libraries are required.

### macOS (Apple Silicon and Intel)

1. Install Xcode Command Line Tools (provides the system linker):

   ```bash
   xcode-select --install
   ```

2. Install rustup if needed and verify the toolchain version:

   ```bash
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
   source "$HOME/.cargo/env"
   rustc --version   # should be 1.90 or newer
   ```

3. Clone and build inside the `bhistorian/` workspace directory:

   ```bash
   git clone https://github.com/DannyAbc/BatteryHistorian-V3.git
   cd BatteryHistorian-V3/bhistorian
   cargo build --release --bin bhistorian --bin bh-vendor-convert
   ```

4. Binaries land in `bhistorian/target/release/`:
   - `bhistorian` — main binary; locally compiled binaries run directly without Gatekeeper quarantine prompts.
   - `bh-vendor-convert` — vendor converter; cargo places both in the same directory, where `bhistorian` finds it automatically.

   Try it out:

   ```bash
   ./target/release/bhistorian report --input ~/Downloads/bugreport.zip --out ~/Desktop/bh-out --open
   # Or start the web UI:
   ./target/release/bhistorian serve --port 9999
   ```

> Note: `.cargo/config.toml` only configures a linker for the `x86_64-pc-windows-gnu` target and does not affect macOS builds. If you downloaded a "Source code (zip)" archive from GitHub, unzip it and run the same `cargo build` inside its `bhistorian/` directory.

### Windows (source)

- Recommended: MSVC toolchain with the "Desktop development with C++" workload in Visual Studio Build Tools. Run `cargo build --release --bin bhistorian --bin bh-vendor-convert` from `bhistorian/`.
- For `x86_64-pc-windows-gnu`, note that `.cargo/config.toml` sets `zigcc.exe` as the linker for that target; adjust it for your environment or remove it to use MSVC.

### Linux (source)

Install a basic C toolchain (e.g. `sudo apt install build-essential` on Debian/Ubuntu), then run `cargo build --release --bin bhistorian --bin bh-vendor-convert` in `bhistorian/`. Use `serve --no-open` on headless machines.

## Scope and limitations worth knowing

- **Primary baseline is Android 12+ (checkin `vers` 35/36)**. Selected legacy checkin projections cover `vers` 11–21. On `vers` 22–34, unsupported modern tabs are hidden and explained in Summary and the Capabilities panel; `vers` 37+ falls back to restricted parsing instead of guessing field positions.
- **Per-app mAh is a model estimate, not a direct measurement.** When window-aligned evidence isn't available, the report shows `—` instead of fabricating numbers.
- **The web server runs one analysis job at a time** to protect local memory and disk; concurrent submissions get a friendly busy response.
- **Vendor extensions use a JSON data contract (`vendor-extension/v1`), not loadable plugins.** External converters can produce that JSON and mount it via `analyze --vendor-extension`; `report` and `serve` handle automatic detection of built-in supported formats.
