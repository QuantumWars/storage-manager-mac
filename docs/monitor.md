# Live monitor: plan

Inspired by [Stats](https://github.com/exelban/stats) (MIT licence). The features and the places
where macOS keeps each figure were learned from it. The code here is our own, in Rust.

## What is new

| Area | Shows | Read from |
|---|---|---|
| Processor | Load in total and per core, clock speed, load average, time since start | `host_processor_info`, IOReport |
| Graphics | Load, memory, share per app | `IOAccelerator` |
| Disk activity | Read and write speed, apps that write most, SSD wear and health | `IOBlockStorageDriver`, NVMe SMART |
| Network | Speed, address, router, Wi-Fi signal, share per app, totals | `NET_RT_IFLIST2`, SystemConfiguration, CoreWLAN, `nettop` |
| Battery | Charge, time left, health, cycles, power, what keeps the Mac awake, Bluetooth devices | `AppleSmartBattery`, IOPM, `system_profiler` |
| Sensors | Temperatures, fans, power by part | SMC (read only), IOReport |
| Use by app | Processor time, disk writes, energy and network per app and day | `proc_pid_rusage`, `ps`, `nettop` |

- **Window:** pages Live, Processor, Memory, Disk activity, Network, Battery, Sensors and Settings.
  Charts show the last minutes, 24 hours, 7 days or 30 days.
- **Menu bar:** up to eight items, some with a small graph, and a number if wanted. The person
  picks them.
- **Alerts:** heat, SSD wear, a busy app, a low battery and a battery at 80%, next to the three
  that exist. Each can be turned off.
- **Command line:** `storage-manager live [--json]`.

## Left out, and why

- **Fan control:** it needs an admin helper. This app never asks for admin rights.
- **Public IP address and ping:** they need a request to an outside server. This app sends nothing.
- **Wi-Fi name:** macOS gives it only to apps that may know the location.
- **Remote access, world clocks:** they have nothing to do with storage or memory.
- **Power of the processor and the memory:** macOS 27 no longer tells normal apps. The power of
  the graphics and of the whole Mac is shown.

## Limits

- The menu bar program stays under 100 MB and 1% of one processor core.
- Almost all of its cost is macOS painting the items again. So new figures come every 5 seconds,
  a picture that looks the same is not sent, and nothing is painted while the display is off.
- Load, disk, network and battery are compared with `top`, `iostat`, `netstat` and `pmset` by
  `cargo run --release -p live --example compare`.
