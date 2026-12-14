# Sismographe (`fili-stats`)

Sismographe keeps the history of what each application, command and service of this machine uses: processor, memory, network, disk, wakeups, graphics. A small collector measures all day; the window and the commands only read its files.
- Read with the command line, not with the window: `fili-stats top --since 1d --by cpu|bg|mem|disk|net|wake --json`, `fili-stats findings --json` (what looks wrong, last 7 days), `fili-stats report --since 1w --json` (changes since the period before), `fili-stats events --since 1d --json` (starts, ends, versions, sleep).
- One application over time: `fili-stats series NAME METRIC --since 1d --step 10m`; the whole computer: `fili-stats series machine cpu|mem|psi-mem|temp|throttle`. `fili-stats compare APP` puts its versions side by side.
- `bg` is the processor used while no window of the application had the focus. A command run in a terminal never has the focus: its background use is not a fault by itself. "Memory of its own" leaves out what programs share.
- Give figures with their period, and say when the history is short (`fili-stats status`). A finding is a lead, not a proof: check it before blaming a program.
- `fili-stats ctl [--pid PID] action NAME` drives the open window (overview, applications, services, network, findings, reports, hour, day, week, month, refresh): the same actions as its menu. `ctl … state` gives the page, the period and the application shown.
- Never stop or kill a program because of a measure, and never delete the files of `~/.local/state/filigrane/fili-stats/`, without the user's explicit agreement.
