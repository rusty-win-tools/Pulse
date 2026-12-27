# Pulse

Local performance monitor for 64-bit Windows 11. Extract `Pulse-windows-x64.zip`
and open `Pulse.exe`. No installer, elevated permissions or account required.
The interface uses GPUI and requires a working DirectX graphics driver.

## Using Pulse

- **Overview** shows about two minutes of live readings, top CPU users,
  a logical-processor heat strip, and suggestions based on the current sample.
  Click a resource card to open the corresponding hardware page.
  Suggestions flag load, not a proven root cause.
- **Processes**: type to filter, press Backspace to edit or Escape to clear.
  Click a heading to sort, click it again to reverse, or freeze the list.
  **Group by app** combines matching executable names, ignoring case. Click
  a group to expand its individual PIDs in place. Memory sums working sets
  (shared pages may be counted twice); GPU shows the busiest individual engine
  reading in the group. Right-click an app to filter the list or open its
  history. Right-click a process to inspect it, copy its PID or path, open
  its folder, or request **End task** when available. Ending a task is
  immediate after confirmation and can discard unsaved changes. Descriptions
  are name-based hints, not verification of identity or publisher.
  Use the arrow keys to navigate and expand groups, Enter to open a row,
  Shift+F10 or the Menu key for its menu, and Escape to dismiss the menu.
- **Details** offers sortable process columns for CPU, memory, I/O and GPU.
  **App history** compares CPU time, I/O totals and peak usage by executable.
  **Users** and **Services** link sessions and services to their processes.
- **History** records a snapshot about every 10 seconds while running. Review
  the last 24 hours by timestamp. Gaps mean the app or computer was inactive.
  Only the leading process per resource is recorded, not every process.
- **Startup** lists Run keys and Startup folders. Windows event 101 provides
  recent slow-start durations when available. Windows Settings manages startup.
- **CPU cores** switches between physical cores and logical processors when
  Windows supplies a complete mapping. Each tile shows current, average and
  peak use over 60 readings. Physical utilization averages sibling threads.
- **Memory** includes module inventory, available memory, cache, commit,
  kernel pools, faults, disk paging and the largest process working sets.
- **GPU** shows engine activity, dedicated and shared allocations across
  adapters, driver information and graphics memory capacity where available.
- **Storage** compares physical disks and mounted volumes. Select a disk for
  its throughput, queue, latency, partition layout and reported hardware
  details. Live volumes refresh every 15 seconds; partition and reliability
  data reflect the last hardware scan.
- **Network** separates download and upload, with traffic, packet and error
  counters per adapter. Use **Rescan** to refresh static device information.
- **Power** shows the Windows Settings power mode for the current source
  separately from the underlying Control Panel plan. Their names can differ.
  Windows Energy Meter and Power Meter readings and supported discrete Radeon
  driver sensors supply live watts. A CPU + GPU subtotal counts CPU packages
  and measured discrete boards (or chips if board readings are unavailable),
  not nested rails, peripherals, power supply losses or whole-system wall power.
  Zero or unavailable power counters show N/A. Energy in Wh is integrated
  over adjacent recorded samples in the last hour, skipping gaps. History
  details retain individual readings. Battery discharge appears when available.
  ACPI thermal zones are not necessarily CPU temperature sensors. Process
  and relative GPU percentages are not power measurements.
- **Float** opens a separate always-on-top monitor. Minimize the dashboard
  to keep it available. Close all Pulse windows to exit.

Disk activity is derived from physical disk idle time. Process I/O includes
non-disk traffic. Network totals include virtual adapters and can count traffic
more than once. GPU is the busiest Windows GPU engine across adapters.
Missing counters show N/A. No synthetic hardware readings are generated.
Hardware inventory and startup events are read locally via Windows PowerShell.
If these providers are restricted, live performance counters remain independent.

## Local data

Pulse keeps history (including leading executable names), a theme preference
and a session lock under `%LOCALAPPDATA%\Pulse`. History is pruned at startup
and periodically while running. To remove all stored data, close Pulse and
remove this folder. Pulse has no telemetry or cloud backend.

## Build from source

Use stable x64 MSVC Rust with rustfmt and Clippy, Visual Studio C++ desktop
build tools including the x64 CRT, and the Windows SDK. From PowerShell:

```powershell
cargo run --release --locked
.\release.ps1
```

The script checks formatting, runs tests and Clippy, links the portable
executable, and verifies `dist\Pulse-windows-x64.zip`. It also updates
`dist\Pulse.exe` unless it is running. In that case, close Pulse and extract
the updated ZIP before relaunching.
