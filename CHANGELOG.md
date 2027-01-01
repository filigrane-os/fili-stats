# Changelog

## 0.3.1

- Menus: one taller than the window scrolls, a submenu without room beside its menu takes its place with a row to go back,
  and the arrow keys skip separators and unavailable entries in submenus too (fili-ui kit v0.46.0).

## 0.3.0

- Themes may bring ornaments ([decor] of the theme file, see the noel theme): snow, a frame and figures around the window, in the sidebar, on dialogs and buttons. A window that is already open takes them, and gives them back, when the theme changes. Nothing changes under a theme without them (fili-ui kit v0.43.1).

## 0.2.1

- The collector keeps its memory small with the network counter on: connections that never carried anything are left out, and
  the list read at each sample goes back to the system (5.4 MiB of its own after two hours before, about 2 now).

## 0.2.0

- Network counter in the kernel (`fili-stats traffic`, runit service `fili-stats`, optional): UDP and QUIC, short
  connections and the services of root now have a name instead of "traffic of no known program".
- The kernel keeps the name of the program and its parents with each connection: the traffic of one that starts and ends
  between two samples (a `curl`, a `git push`) goes to the program behind it,
  even when that one has ended too.
- A multiplexer (herdr, tmux) has its own line, apart from the terminal it runs in.
- A program that works in bursts is described as such ("6 s of CPU every 2 min") instead of by its average.
- A program that has been busy for hours is followed through a short pause, and reported as still going.
- The time the processor spends slowed down by its own heat is recorded (`fili-stats series machine throttle`) and becomes
  an alert; a processor that stays close to its limit is listed.
- A finding about a local server names the program that loads it ("main client").
- Old days are compacted in a process of their own: the collector no longer keeps their memory (3 MiB).

## 0.1.0

- The collector and the command line (`run`, `top`, `series`, `events`, `findings`, `report`, `compare`, `release`,
  `status`), moved from the Filigrane repository.
- The window (Qt Quick, `Fili.UI`): overview, applications, services, network, findings, reports, and a page per application.
- The bar module: the last hour, who used it, and what uses too much.
