#!/usr/bin/env python3
"""Visitor statistics for pixtorium.com from CloudFront access logs
(docs/requirements/site.md, W-12..W-15). Standard library only.

    scripts/stats.py                    sync the logs, report the last 30 days
    scripts/stats.py --days 7 --no-sync
    scripts/stats.py --exclude-ip 203.0.113.9   leave out your own visits

Writes a text report to the terminal and build/stats.html. Visitors are
counted by a per-day hash of IP address and browser, kept only in memory.
"""
import argparse
import collections
import datetime as dt
import glob
import gzip
import hashlib
import html
import os
import re
import subprocess
import sys
import urllib.parse

OWN_HOSTS = {"pixtorium.com", "www.pixtorium.com"}
BOT = re.compile(
    r"bot|crawl|spider|slurp|curl|wget|python|java/|go-http|headless|monitor|"
    r"preview|facebookexternalhit|lighthouse|scan|check|probe|http-client|"
    r"axios|node-fetch|okhttp|libwww|feed|archive|amazon cloudfront",
    re.I,
)


def unq(s):
    """Log values are percent-encoded, some twice."""
    if s in ("", "-"):
        return ""
    return urllib.parse.unquote(urllib.parse.unquote(s))


def parse_log(lines):
    """Records (dicts) of one CloudFront standard log file's lines."""
    fields = []
    for line in lines:
        line = line.rstrip("\n")
        if line.startswith("#Fields:"):
            fields = line.split(":", 1)[1].split()
            continue
        if not line or line.startswith("#") or not fields:
            continue
        parts = line.split("\t")
        if len(parts) < len(fields):
            continue
        rec = dict(zip(fields, parts))
        yield {
            "date": rec.get("date", ""),
            "edge": rec.get("x-edge-location", ""),
            "ip": rec.get("c-ip", ""),
            "method": rec.get("cs-method", ""),
            "path": rec.get("cs-uri-stem", ""),
            "status": rec.get("sc-status", ""),
            "referer": unq(rec.get("cs(Referer)", "")),
            "ua": unq(rec.get("cs(User-Agent)", "")),
            "query": urllib.parse.parse_qs(unq(rec.get("cs-uri-query", ""))),
        }


def is_bot(ua):
    return not ua or bool(BOT.search(ua))


def ua_info(ua):
    """(device, browser, system) from a user-agent string."""
    u = ua.lower()
    device = "phone" if ("mobile" in u or "iphone" in u or "android" in u) else (
        "tablet" if "ipad" in u or "tablet" in u else "desktop")
    if "edg/" in u:
        browser = "Edge"
    elif "opr/" in u or "opera" in u:
        browser = "Opera"
    elif "firefox" in u or "fxios" in u:
        browser = "Firefox"
    elif "chrome" in u or "crios" in u:
        browser = "Chrome"
    elif "safari" in u:
        browser = "Safari"
    else:
        browser = "Other"
    if "windows" in u:
        system = "Windows"
    elif "iphone" in u or "ipad" in u or "ios" in u:
        system = "iOS"
    elif "android" in u:
        system = "Android"
    elif "mac os" in u or "macintosh" in u:
        system = "macOS"
    elif "linux" in u or "cros" in u:
        system = "Linux"
    else:
        system = "Other"
    return device, browser, system


def source_of(r):
    """Where a visitor came from: ?ref= or ?utm_source=, else the referrer's site."""
    for k in ("ref", "utm_source"):
        if r["query"].get(k):
            return r["query"][k][0]
    host = urllib.parse.urlparse(r["referer"]).hostname or ""
    host = host.removeprefix("www.")
    if not host:
        return "(direct)"
    if host in {h.removeprefix("www.") for h in OWN_HOSTS}:
        return "(this site)"
    return host


def kind_of(r):
    """landing | app | editor | None for one record."""
    ok = r["status"] in ("200", "304", "206")
    if r["method"] != "GET" or not ok:
        return None
    if r["path"] in ("/", "/index.html"):
        return "landing"
    if r["path"] in ("/app/", "/app/index.html"):
        return "app"
    if r["path"].startswith("/app/") and r["path"].endswith("_bg.wasm"):
        return "editor"
    return None


def analyze(records, exclude_ips=(), start=None):
    """Counts for a report from parsed records (bots and excluded IPs out)."""
    days = collections.defaultdict(lambda: collections.defaultdict(set))
    views = collections.Counter()
    sources = collections.defaultdict(set)
    devices, browsers, systems, edges = (collections.defaultdict(set) for _ in range(4))
    clicks = collections.defaultdict(set)  # which link opened the app
    funnel = collections.defaultdict(lambda: collections.defaultdict(set))
    skipped_bots = 0
    for r in records:
        if start and r["date"] < start:
            continue
        kind = kind_of(r)
        if kind is None:
            continue
        if r["ip"] in exclude_ips:
            continue
        if is_bot(r["ua"]):
            skipped_bots += 1
            continue
        # A visitor for a day: never stored beyond this run, never printed.
        vid = hashlib.sha256(f'{r["date"]}|{r["ip"]}|{r["ua"]}'.encode()).hexdigest()[:16]
        day = r["date"]
        days[day][kind].add(vid)
        funnel[day][kind].add(vid)
        if kind == "landing":
            views[day] += 1
            sources[source_of(r)].add(vid)
            d, b, s = ua_info(r["ua"])
            devices[d].add(vid)
            browsers[b].add(vid)
            systems[s].add(vid)
            edges[r["edge"][:3]].add(vid)
        if kind == "app":
            frm = r["query"].get("from", [""])[0]
            if frm:
                clicks[f"link: {frm}"].add(vid)
            elif source_of(r) == "(this site)":
                clicks["link: (untagged)"].add(vid)
            else:
                clicks[f"arrived: {source_of(r)}"].add(vid)
    total = lambda key: len({v for d in days.values() for v in d[key]})
    return {
        "days": {d: {k: len(v) for k, v in c.items()} | {"views": views[d]}
                 for d, c in sorted(days.items())},
        "visitors": total("landing"),
        "page_views": sum(views.values()),
        "app_opens": total("app"),
        "editor_loads": total("editor"),
        "same_day": sum(len(f["landing"] & f["app"]) for f in funnel.values()),
        "sources": {k: len(v) for k, v in sources.items()},
        "devices": {k: len(v) for k, v in devices.items()},
        "browsers": {k: len(v) for k, v in browsers.items()},
        "systems": {k: len(v) for k, v in systems.items()},
        "places": {k: len(v) for k, v in edges.items()},
        "clicks": {k: len(v) for k, v in clicks.items()},
        "bots": skipped_bots,
    }


def top(d, n=10):
    return sorted(d.items(), key=lambda kv: (-kv[1], kv[0]))[:n]


def text_report(s, days):
    out = [f"pixtorium.com, last {days} days (bots left out: {s['bots']} requests)", ""]
    out.append(f"Visitors to the landing page   {s['visitors']}  ({s['page_views']} page views)")
    out.append(f"Opened the editor (/app/)      {s['app_opens']}")
    out.append(f"  of them on the same day      {s['same_day']}")
    out.append(f"First-time editor downloads    {s['editor_loads']}  (returning visitors use their cached copy)")
    if s["visitors"]:
        out.append(f"Click-through                  {100 * s['same_day'] / s['visitors']:.0f}% of visitors opened the editor the same day")
    for title, key in (("Opened the editor from", "clicks"), ("Came from", "sources"),
                       ("Devices", "devices"), ("Browsers", "browsers"),
                       ("Systems", "systems"), ("Nearest CloudFront location", "places")):
        out += ["", title + ":"] + [f"  {v:5d}  {k}" for k, v in top(s[key])] or [""]
    out += ["", "Per day (visitors / editor opens):"]
    for d, c in s["days"].items():
        out.append(f"  {d}  {c.get('landing', 0):4d} / {c.get('app', 0):4d}")
    return "\n".join(out)


def html_report(s, days):
    def bars(title, d):
        rows = top(d)
        m = max([v for _, v in rows] or [1])
        body = "".join(
            f'<tr><td>{html.escape(k)}</td><td class="n">{v}</td>'
            f'<td><div class="bar" style="width:{100 * v / m:.0f}%"></div></td></tr>'
            for k, v in rows)
        return f"<section><h2>{html.escape(title)}</h2><table>{body}</table></section>"
    series = s["days"]
    m = max([c.get("landing", 0) for c in series.values()] or [1])
    cols = "".join(
        f'<div class="col" title="{d}: {c.get("landing", 0)} visitors, {c.get("app", 0)} opened the editor">'
        f'<div class="v" style="height:{100 * c.get("landing", 0) / m:.0f}%"></div>'
        f'<div class="a" style="height:{100 * c.get("app", 0) / m:.0f}%"></div></div>'
        for d, c in series.items())
    big = lambda n, t: f'<div class="big"><b>{n}</b><span>{html.escape(t)}</span></div>'
    return f"""<!doctype html><meta charset="utf-8"><title>Pixtorium visitors</title>
<style>body{{font:15px system-ui;margin:2rem auto;max-width:880px;padding:0 1rem;color:#222}}
h1{{font-size:1.4rem}}h2{{font-size:1rem;margin:1.4rem 0 .3rem}}
.big{{display:inline-block;margin:0 1.6rem .6rem 0}}.big b{{display:block;font-size:2rem}}
.big span{{color:#666;font-size:.85rem}}table{{width:100%;border-collapse:collapse}}
td{{padding:2px 6px}}.n{{width:3rem;text-align:right}}td:last-child{{width:55%}}
.bar{{background:#0a9;height:.8rem;border-radius:3px}}
.chart{{display:flex;align-items:flex-end;gap:2px;height:120px;border-bottom:1px solid #ccc}}
.col{{flex:1;position:relative;height:100%}}.v{{position:absolute;bottom:0;width:100%;background:#9cd}}
.a{{position:absolute;bottom:0;width:60%;left:20%;background:#0a9}}</style>
<h1>pixtorium.com, last {days} days</h1>
{big(s['visitors'], 'visitors to the landing page')}{big(s['page_views'], 'page views')}
{big(s['app_opens'], 'opened the editor')}{big(s['same_day'], 'on the same day as the visit')}
{big(s['editor_loads'], 'first-time editor downloads')}
<h2>Per day: visitors (light) and editor opens (dark)</h2><div class="chart">{cols}</div>
{bars('Opened the editor from', s['clicks'])}{bars('Came from', s['sources'])}
{bars('Devices', s['devices'])}{bars('Browsers', s['browsers'])}
{bars('Systems', s['systems'])}{bars('Nearest CloudFront location', s['places'])}
<p style="color:#888;font-size:.8rem">From CloudFront access logs. Bots left out ({s['bots']} requests).
Visitors are counted per day by a hash of IP address and browser.</p>"""


def read_dir(path):
    for f in sorted(glob.glob(os.path.join(path, "**", "*.gz"), recursive=True)):
        with gzip.open(f, "rt", errors="replace") as fh:
            yield from parse_log(fh)


def sync(path):
    account = subprocess.run(["aws", "sts", "get-caller-identity", "--query", "Account", "--output", "text"],
                             capture_output=True, text=True, check=True).stdout.strip()
    subprocess.run(["aws", "s3", "sync", f"s3://pixtorium-logs-{account}/cf/", path, "--only-show-errors"],
                   check=True)


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--days", type=int, default=30)
    ap.add_argument("--dir", default="build/logs")
    ap.add_argument("--html", default="build/stats.html")
    ap.add_argument("--no-sync", action="store_true")
    ap.add_argument("--exclude-ip", action="append", default=[])
    a = ap.parse_args(argv)
    os.makedirs(a.dir, exist_ok=True)
    if not a.no_sync:
        sync(a.dir)
    start = (dt.date.today() - dt.timedelta(days=a.days)).isoformat()
    s = analyze(read_dir(a.dir), set(a.exclude_ip), start)
    print(text_report(s, a.days))
    os.makedirs(os.path.dirname(a.html) or ".", exist_ok=True)
    with open(a.html, "w") as f:
        f.write(html_report(s, a.days))
    print(f"\nwrote {a.html}")


if __name__ == "__main__":
    sys.exit(main())
