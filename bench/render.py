#!/usr/bin/env python3
"""Writes the numbers in results/raw.tsv into docs/index.html and the two READMEs.

Each target has `<!-- bench:NAME:begin -->` and `<!-- bench:NAME:end -->` markers, and this
script replaces what is between them. Run it after `./run.sh`.
"""
import collections
import pathlib
import re
import statistics

HERE = pathlib.Path(__file__).resolve().parent
OUTAGE_SECONDS = 2
OUTAGES = 20

WORKLOADS = [
    ("closed", "1", "closed", "1 thread"),
    ("flaky", "1", "1 in 10 fails", "1 thread"),
    ("open", "1", "open, rejecting", "1 thread"),
    ("closed", "8", "closed", "8 threads"),
    ("flaky", "8", "1 in 10 fails", "8 threads"),
    ("open", "8", "open, rejecting", "8 threads"),
    ("rate", "1", "rate mode", "1 thread"),
    ("rate", "8", "rate mode", "8 threads"),
    ("calls", "1", "window of calls", "1 thread"),
    ("calls", "8", "window of calls", "8 threads"),
    ("watched", "1", "closed, watched", "1 thread"),
]
RIVALS = [
    ("failsafe", "failsafe", "failsafe 1.3 (Rust)"),
    ("gobreaker", "gobreaker", "gobreaker 2.4 (Go)"),
    ("rust-port", "rust port", "the same design in Rust"),
    ("locked", "mutex", "the same logic behind a Blood Mutex"),
]
OUTAGE_ROWS = [
    ("breaker", "breaker", "Blood", True),
    ("rust-port", "rust port", "Rust", False),
    ("failsafe", "failsafe", "Rust", False),
    ("gobreaker", "gobreaker", "Go", False),
    ("blood-none", "no breaker", "Blood", False),
    ("rust-none", "no breaker", "Rust", False),
    ("go-none", "no breaker", "Go", False),
]


def load():
    """Returns, over all runs: the median time per workload, its lowest and highest run, the
    median outage counts, and the number of runs."""
    times_by_run = collections.defaultdict(list)
    outage = collections.defaultdict(lambda: collections.defaultdict(list))
    runs = set()
    for line in (HERE / "results" / "raw.tsv").read_text().splitlines():
        run, *f = line.split("\t")
        runs.add(run)
        if f[1] == "outage":
            outage[f[0]][run].append(tuple(int(x) for x in f[3:6]))
        else:
            times_by_run[(f[0], f[1], f[2])].append(float(f[3]))
    micro = {k: statistics.median(v) for k, v in times_by_run.items()}
    spread = {k: (min(v), max(v)) for k, v in times_by_run.items()}
    # Each run's outage result is the median of its own repeats.
    medians = {}
    for impl, by_run in outage.items():
        per_run = [tuple(statistics.median(col) for col in zip(*v)) for v in by_run.values()]
        medians[impl] = tuple(statistics.median(col) for col in zip(*per_run))
    return micro, spread, medians, len(runs)


def ns(x):
    return f"{x:.2f} ns" if x < 10 else f"{x:.1f} ns" if x < 100 else f"{x:,.0f} ns"


def times(x):
    return f"{x:.1f}×" if x < 10 else f"{x:,.0f}×"


def ratio(ours, rival):
    if rival >= ours * 1.05:
        return f"{times(rival / ours)} faster", ""
    if ours >= rival * 1.05:
        return f"{times(ours / rival)} slower", " slower"
    return "the same", " slower"


def millions(x):
    return f"{x / 1e6:.1f} M"


def chart(micro, runs):
    out = ['  <div class="wide tabs">']
    for i, (key, _, _) in enumerate(RIVALS):
        out.append(f'    <input type="radio" name="rival" id="rival-{key}"{" checked" if i == 0 else ""}>')
    out.append('    <nav class="tabbar" aria-label="Compared with">')
    for key, tab, _ in RIVALS:
        out.append(f'      <label for="rival-{key}">{tab}</label>')
    out.append("    </nav>")
    for key, tab, full in RIVALS:
        out.append('    <section class="panel">')
        out.append('      <div class="chart" role="table" aria-label="Time per guarded call, breaker against ' + full + '">')
        out.append('        <span class="h">time per call</span><span class="h ours">breaker</span>'
                   f'<span class="h"></span><span class="h n">breaker</span><span class="h n">{tab}</span>')
        for work, threads, label, where in WORKLOADS:
            if (key, work, threads) not in micro:
                continue
            ours, rival = micro[("breaker", work, threads)], micro[(key, work, threads)]
            top = max(ours, rival)
            text, cls = ratio(ours, rival)
            tip = f"breaker {ns(ours)}, {tab} {ns(rival)} per call"
            out.append(
                f'        <span class="what" title="{tip}">{label}, {where}</span>'
                f'<span class="bars" title="{tip}"><i class="ours" style="width:{ours / top * 100:.2f}%"></i>'
                f'<i class="rival" style="width:{rival / top * 100:.2f}%"></i></span>'
                f'<span class="ratio{cls}">{text}</span>'
                f'<span class="n" data-who="breaker">{ns(ours)}</span>'
                f'<span class="n rival" data-who="{tab}">{ns(rival)}</span>')
        out.append("      </div>")
        out.append(f'      <p class="legend"><span><i class="ours"></i>breaker</span><span><i class="rival"></i>{full}</span>'
                   f"<span>median of {runs} runs. bars are scaled within each row. shorter is better. "
                   "8-thread numbers move between runs, some by 2× or more.</span></p>")
        out.append("    </section>")
    out.append("  </div>")
    return "\n".join(out)


def lead(micro):
    ours = micro[("breaker", "closed", "1")]
    failsafe = micro[("failsafe", "closed", "1")]
    gobreaker = micro[("gobreaker", "closed", "1")]
    return (f'    <p class="say"><span class="stamp">{ns(ours)}</span> per guarded call on a closed breaker. '
            f'failsafe takes <strong>{times(failsafe / ours)}</strong> as long, '
            f'gobreaker <strong>{times(gobreaker / ours)}</strong>.</p>')


def outage_html(medians):
    out = ['  <div class="wide scroll narrow">', '    <table class="lower">',
           "      <thead><tr><th>breaker</th><th class=\"n\">calls served / s</th>"
           "<th class=\"n\">failed per outage</th></tr></thead>", "      <tbody>"]
    for key, name, lang, ours in OUTAGE_ROWS:
        ok, failed, _ = medians[key]
        row = (f"<th>{name} <span class=\"dim\">{lang}</span></th><td class=\"n\">{millions(ok / OUTAGE_SECONDS)}</td>"
               f"<td class=\"n\">{failed / OUTAGES:,.0f}</td>")
        cls = ' class="ours"' if ours else ""
        out.append(f"        <tr{cls}>{row}</tr>")
    out += ["      </tbody>", "    </table>", "  </div>"]
    return "\n".join(out)


def markdown(micro, medians):
    impls = ["breaker", "rust-port", "locked", "failsafe", "gobreaker"]
    head = ["Workload", "Threads", "breaker (Blood)", "Rust port", "Blood mutex", "failsafe", "gobreaker"]
    lines = ["| " + " | ".join(head) + " |", "|---|---|" + "---:|" * len(impls)]
    for work, threads, label, _ in WORKLOADS:
        cells = [ns(micro[(i, work, threads)]) if (i, work, threads) in micro else "n/a" for i in impls]
        lines.append(f"| {label.capitalize()} | {threads} | " + " | ".join(cells) + " |")
    lines += ["", "| Outage scenario | Language | Calls served / s | Failed calls per outage |", "|---|---|---:|---:|"]
    for key, name, lang, _ in OUTAGE_ROWS:
        ok, failed, _ = medians[key]
        lines.append(f"| {name} | {lang} | {millions(ok / OUTAGE_SECONDS)} | {failed / OUTAGES:,.0f} |")
    return "\n".join(lines)


def readme(micro, medians, runs):
    impls = ["breaker", "failsafe", "gobreaker"]
    rows = [("closed", "1"), ("open", "1"), ("closed", "8"), ("rate", "1"), ("rate", "8")]
    labels = {(w, t): f"{label.capitalize()}, {where}" for w, t, label, where in WORKLOADS}
    lines = ["| Time per guarded call | breaker | failsafe (Rust) | gobreaker (Go) |", "|---|---:|---:|---:|"]
    for work, threads in rows:
        cells = [ns(micro[(i, work, threads)]) for i in impls]
        lines.append(f"| {labels[(work, threads)]} | " + " | ".join(cells) + " |")
    served = [millions(medians[i][0] / OUTAGE_SECONDS) for i in impls]
    lines += ["", f"Apple M1 Pro, medians of {runs} runs. The 8-thread numbers move between runs, some by 2× or more. "
              f"The same design ported to Rust takes "
              f"{ns(micro[('rust-port', 'closed', '1')])} on the closed path, so the gap is the design and not the language.",
              "", f"With 8 threads sharing one breaker through 20 short outages, breaker serves {served[0]} calls a second, "
              f"failsafe {served[1]} and gobreaker {served[2]}."]
    return "\n".join(lines)


def spread_markdown(micro, spread):
    """How far each number moved between runs, for breaker and the two libraries."""
    impls = [("breaker", "breaker"), ("failsafe", "failsafe"), ("gobreaker", "gobreaker")]
    lines = ["| Workload | Threads | " + " | ".join(f"{name}, lowest to highest run" for _, name in impls) + " |",
             "|---|---|" + "---:|" * len(impls)]
    for work, threads, label, _ in WORKLOADS:
        cells = []
        for key, _ in impls:
            if (key, work, threads) not in spread:
                cells.append("n/a")
                continue
            low, high = spread[(key, work, threads)]
            cells.append(f"{ns(low).removesuffix(' ns')} to {ns(high)} ({high / low:.2f}×)")
        lines.append(f"| {label.capitalize()} | {threads} | " + " | ".join(cells) + " |")
    return "\n".join(lines)

def fill(path, blocks):
    text = path.read_text()
    for name, body in blocks.items():
        pattern = re.compile(rf"(<!-- bench:{name}:begin -->\n).*?(<!-- bench:{name}:end -->)", re.S)
        text, count = pattern.subn(lambda m: m.group(1) + body + "\n" + m.group(2), text)
        if count != 1:
            raise SystemExit(f"{path}: expected one bench:{name} block, found {count}")
    path.write_text(text)


def main():
    micro, spread, medians, runs = load()
    fill(HERE.parent / "docs" / "index.html",
         {"lead": lead(micro), "chart": chart(micro, runs), "outage": outage_html(medians)})
    fill(HERE / "README.md", {"tables": markdown(micro, medians), "spread": spread_markdown(micro, spread)})
    fill(HERE.parent / "README.md", {"readme": readme(micro, medians, runs)})


if __name__ == "__main__":
    main()
