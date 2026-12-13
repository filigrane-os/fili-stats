// Numbers as they are written in the window: the unit is chosen from the size of the value, the separators from the language.
import QtQuick
import Fili.Stats

QtObject {
    id: fmt
    function num(v, digits) { return Number(v).toLocaleString(Qt.locale(), "f", digits); }
    function auto(v) { return num(v, v >= 100 ? 0 : v >= 10 ? 1 : 2); }
    function pct(v) { return (v > 0 && v < 0.01 ? "< " + num(0.01, 2) : v >= 100 ? num(v, 0) : v >= 10 ? num(v, 1) : num(v, 2)) + " %"; }
    function mib(v) { return v >= 1024 ? num(v / 1024, v >= 10240 ? 1 : 2) + " " + Fili.tr("GiB") : num(v, v >= 10 || v === 0 ? 0 : 1) + " " + Fili.tr("MiB"); }
    function bytes(v) {
        return v >= 1073741824 ? num(v / 1073741824, v >= 10737418240 ? 1 : 2) + " " + Fili.tr("GiB")
             : v >= 1048576 ? num(v / 1048576, v >= 104857600 ? 0 : 1) + " " + Fili.tr("MiB")
             : v >= 1024 ? num(v / 1024, 0) + " " + Fili.tr("KiB")
             : num(v, 0) + " " + Fili.tr("B");
    }
    function rate(v) { return Fili.tr("%1/s").replace("%1", bytes(v)); }
    function span(s) {
        const m = Math.round(s / 60);
        return m < 60 ? Fili.tr("%1 min").replace("%1", m)
             : m < 2880 ? Fili.tr("%1 h %2").replace("%1", Math.floor(m / 60)).replace("%2", String(m % 60).padStart(2, "0"))
             : Fili.tr("%1 days").replace("%1", num(m / 1440, 1));
    }
    function value(v, unit) {
        return v === null || v === undefined ? "–"
             : unit === "pct" ? pct(v) : unit === "mib" ? mib(v) : unit === "bytes" ? bytes(v) : unit === "rate" ? rate(v)
             : unit === "span" ? span(v) : auto(v);
    }
    // The first round value above `v`: 1, 2, 5 times a power of ten, in the unit it will be written with
    function ceiling(v, unit) {
        let base = 1;
        if (unit === "rate" || unit === "bytes") { base = 1024; while (v / base >= 1024) base *= 1024; }
        else if (unit === "mib" && v >= 1024) base = 1024;
        const x = Math.max(v / base, unit === "pct" ? 1 : unit === "mib" && base === 1 ? 10 : 1);
        const p = Math.pow(10, Math.floor(Math.log10(x)));
        for (const k of [1, 1.5, 2, 3, 4, 5, 6, 8, 10])
            if (k * p >= x - 1e-9)
                return k * p * base;
        return 10 * p * base;
    }
    // A graduation: round values need no zeros after the separator ("8 GiB", not "8,00 GiB")
    function axis(v, unit) {
        const mark = Qt.locale().decimalPoint;
        const [number, ...rest] = value(v, unit).split(" ");
        return [number.indexOf(mark) < 0 ? number : number.replace(/0+$/, "").replace(new RegExp("\\" + mark + "$"), ""), ...rest].join(" ");
    }
    function clock(t) { return new Date(t * 1000).toLocaleTimeString(Qt.locale(), "HH:mm"); }
    function day(t) { return new Date(t * 1000).toLocaleDateString(Qt.locale(), "ddd d"); }
    function moment(t, step) { return step >= 3600 ? day(t) + " " + clock(t) : clock(t); }
    // What changed since the period before, "" when it is not known or too small to be worth a word
    function change(pair) {
        if (!pair || pair[1] <= 0)
            return "";
        const r = pair[0] / pair[1] - 1;
        if (Math.abs(r) < 0.1)
            return "";
        return r > 4 ? Fili.tr("%1 times more").replace("%1", num(r + 1, 0)) : (r > 0 ? "+" : "−") + num(Math.abs(r) * 100, 0) + " %";
    }
}
