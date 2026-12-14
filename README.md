# Sismographe (fili-stats)

The history of what each application, command and service of a [Filigrane](https://github.com/filigrane-os/filigrane)
computer uses: processor, memory, network, disk, wakeups, graphics, with the trends and what looks wrong.

Two programs:

- `fili-stats`: the collector and the command line. It reads `/proc` every 30 seconds, never loads Qt, needs no
  privilege, and writes small text files in `~/.local/state/filigrane/fili-stats/` (one a day, downsampled as they age).
- `fili-stats-window`: the window, opened by `fili-stats` without a command (or `sismographe`).

## Window

Overview, applications, services, network, findings (what stood out in the last 7 days) and reports, over the last hour,
24 hours, 7 days or 30 days. A row opens the page of its application: its curves and its versions side by side.
Arguments: `--page NAME`, `--period hour|day|week|month`, `--app KIND:PROGRAM`.

The bar module (`shell/fili-bar/stats/`) stays in the drawer until something uses too much; its panel shows the last hour.

## Command line

    fili-stats run                            the collector (one per user, started with the session)
    fili-stats top --since 1d --by net        who used the most
    fili-stats series NAME METRIC             the points of a curve, as JSON
    fili-stats findings                       loops, leaks, background use, regressions between versions
    fili-stats report --since 1w              top consumers, and what changed since the week before
    fili-stats compare APP                    the versions of an application side by side
    fili-stats traffic on|off|show            the network counter in the kernel (on and off: root)
    fili-stats status                         what the collector itself costs

Most commands take `--json`; `fili-stats help` lists everything.

## What the figures mean

- Processor is in % of one core. "In the background" is the share used while no window of the application had the focus.
- "Memory of its own" is what the programs allocated themselves, without what they share.
- Network counts TCP per program; the rest (UDP, connections that ended between two samples) is "traffic of no known
  program". With the `fili-stats` service (below) the kernel counts every connection, UDP included.

## Build

`make dev run` builds and opens the window from the sources; `make check` runs every check; `sudo make install` installs.
Rust, Qt 6 (declarative, SVG) and the kit [`fili-ui`](https://github.com/filigrane-os/fili-ui), pinned in `Cargo.toml`.

## Network counter

Optional. Without privilege the kernel only tells the bytes of TCP connections, so video over QUIC or a download by a
root service has no name. The runit service `fili-stats` loads three small eBPF programs that add up bytes per
connection, with the process that opened it its name and its parents, kept once it has ended; nothing else runs as root. They record no address, port or content. The
collector uses the counter when it is there and goes on without it otherwise.

    sudo ln -s /etc/sv/fili-stats /var/service/      enable
    sudo rm /var/service/fili-stats                  disable: the counter is removed from the kernel
