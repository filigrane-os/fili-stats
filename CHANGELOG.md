# Changelog

## 0.2.0

- Network counter in the kernel (`fili-stats traffic`, runit service `fili-stats`, optional): UDP and QUIC, short
  connections and the services of root now have a name instead of "traffic of no known program".
- A program that works in bursts is described as such ("6 s of CPU every 2 min") instead of by its average.
- A program that has been busy for hours is followed through a short pause, and reported as still going.
- A finding about a local server names the program that loads it ("main client").

## 0.1.0

- The collector and the command line (`run`, `top`, `series`, `events`, `findings`, `report`, `compare`, `release`,
  `status`), moved from the Filigrane repository.
- The window (Qt Quick, `Fili.UI`): overview, applications, services, network, findings, reports, and a page per application.
- The bar module: the last hour, who used it, and what uses too much.
