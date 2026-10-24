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
import csv
import datetime as dt
import glob
import gzip
import hashlib
import html
import json
import os
import re
import subprocess
import sys
import urllib.parse
import urllib.request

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
            "bytes": int(rec.get("sc-bytes", "0") or 0) if rec.get("sc-bytes", "0").isdigit() else 0,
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
    if r["path"].startswith("/downloads/") and len(r["path"]) > len("/downloads/"):
        return "download"
    return None


def platform_of(name):
    """W-27: the system an installer is for, from its file name."""
    n = name.lower()
    if "windows" in n:
        return "Windows ARM64" if "arm64" in n else "Windows x64"
    if "macos" in n or n.endswith(".dmg"):
        return "macOS"
    if n.endswith(".deb"):
        return "Linux (.deb)"
    if n.endswith(".rpm"):
        return "Linux (.rpm)"
    return "Other"


def download_source(r):
    """W-27: where a download was started: the download page, another page
    of the site, or the site (or ref tag) that linked to the file."""
    host = (urllib.parse.urlparse(r["referer"]).hostname or "").removeprefix("www.")
    if host in {h.removeprefix("www.") for h in OWN_HOSTS}:
        path = urllib.parse.urlparse(r["referer"]).path
        return "download page" if path.startswith("/download") else f"this site ({path or '/'})"
    return source_of(r)


class Countries:
    """W-28: an IP address's country, from DB-IP's free IP-to-country table
    (CSV of first address, last address, country code), held in memory."""

    def __init__(self, rows=()):
        import ipaddress
        self._ip = ipaddress.ip_address
        self.starts, self.ends, self.codes = [], [], []
        for first, last, code in sorted(((int(self._ip(a)), int(self._ip(b)), c) for a, b, c in rows)):
            self.starts.append(first)
            self.ends.append(last)
            self.codes.append(code)

    @classmethod
    def load(cls, path):
        if not path or not os.path.exists(path):
            return cls()
        opener = gzip.open if path.endswith(".gz") else open
        with opener(path, "rt") as f:
            return cls(tuple(row[:3]) for row in csv.reader(f) if len(row) >= 3)

    def __call__(self, ip):
        import bisect
        if not self.starts:
            return "?"
        try:
            n = int(self._ip(ip))
        except ValueError:
            return "?"
        i = bisect.bisect_right(self.starts, n) - 1
        return self.codes[i] if i >= 0 and n <= self.ends[i] else "?"


def installer_sizes(path="deploy/downloads.json"):
    """The installers' sizes by file name (W-27), if the list is there."""
    try:
        with open(path) as f:
            return {x["name"]: x["size"] for x in json.load(f)["files"]}
    except (OSError, ValueError, KeyError):
        return {}


def analyze(records, exclude_ips=(), start=None, country=None, sizes=None):
    """Counts for a report from parsed records (bots and excluded IPs out)."""
    days = collections.defaultdict(lambda: collections.defaultdict(set))
    views = collections.Counter()
    sources = collections.defaultdict(set)
    devices, browsers, systems, edges = (collections.defaultdict(set) for _ in range(4))
    clicks = collections.defaultdict(set)  # which link opened the app
    funnel = collections.defaultdict(lambda: collections.defaultdict(set))
    countries = collections.defaultdict(set)
    # W-27: bytes each visitor got of each installer (ranges add up).
    got = collections.defaultdict(int)
    got_from = {}
    country = country or (lambda ip: "?")
    sizes = sizes or {}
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
        if kind == "download":
            name = r["path"].rsplit("/", 1)[1]
            key = (day, vid, name)
            got[key] += r["bytes"]
            got_from.setdefault(key, (download_source(r), country(r["ip"])))
            continue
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
            countries[country(r["ip"])].add(vid)
        if kind == "app":
            frm = r["query"].get("from", [""])[0]
            if frm:
                clicks[f"link: {frm}"].add(vid)
            elif source_of(r) == "(this site)":
                clicks["link: (untagged)"].add(vid)
            else:
                clicks[f"arrived: {source_of(r)}"].add(vid)
    # A download counts once it reached 95 % of the file (unknown files:
    # once a megabyte arrived).
    dl_files, dl_platforms, dl_sources, dl_countries = (collections.Counter() for _ in range(4))
    dl_days = collections.Counter()
    for (day, _vid, name), n in got.items():
        need = sizes.get(name, 0) * 0.95 if name in sizes else 1_000_000
        if n < need:
            continue
        src, cc = got_from[(day, _vid, name)]
        dl_files[name] += 1
        dl_platforms[platform_of(name)] += 1
        dl_sources[src] += 1
        dl_countries[cc] += 1
        dl_days[day] += 1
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
        "countries": {k: len(v) for k, v in countries.items()},
        "downloads": sum(dl_files.values()),
        "download_files": dict(dl_files),
        "download_platforms": dict(dl_platforms),
        "download_sources": dict(dl_sources),
        "download_countries": dict(dl_countries),
        "download_days": dict(sorted(dl_days.items())),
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
    out.append(f"Installers downloaded          {s['downloads']}  (complete downloads)")
    if s["visitors"]:
        out.append(f"Click-through                  {100 * s['same_day'] / s['visitors']:.0f}% of visitors opened the editor the same day")
    for title, key in (("Opened the editor from", "clicks"), ("Came from", "sources"),
                       ("Devices", "devices"), ("Browsers", "browsers"),
                       ("Systems", "systems"), ("Countries", "countries"),
                       ("Downloads by system", "download_platforms"), ("Downloads by file", "download_files"),
                       ("Downloads started from", "download_sources"), ("Downloads by country", "download_countries")):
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
{big(s['editor_loads'], 'first-time editor downloads')}{big(s['downloads'], 'installers downloaded')}
<h2>Per day: visitors (light) and editor opens (dark)</h2><div class="chart">{cols}</div>
{bars('Opened the editor from', s['clicks'])}{bars('Came from', s['sources'])}
{bars('Devices', s['devices'])}{bars('Browsers', s['browsers'])}
{bars('Systems', s['systems'])}{bars('Countries', s['countries'])}
{bars('Downloads by system', s['download_platforms'])}{bars('Downloads started from', s['download_sources'])}
{bars('Downloads by country', s['download_countries'])}{bars('Downloads by file', s['download_files'])}
<p style="color:#888;font-size:.8rem">From CloudFront access logs. Bots left out ({s['bots']} requests).
Visitors are counted per day by a hash of IP address and browser. A download counts once 95 % of the
file arrived. Countries: IP to country data by <a href="https://db-ip.com">DB-IP</a> (CC BY 4.0).</p>"""


def read_dir(path):
    for f in sorted(glob.glob(os.path.join(path, "**", "*.gz"), recursive=True)):
        with gzip.open(f, "rt", errors="replace") as fh:
            yield from parse_log(fh)


def sync(path):
    account = subprocess.run(["aws", "sts", "get-caller-identity", "--query", "Account", "--output", "text"],
                             capture_output=True, text=True, check=True).stdout.strip()
    subprocess.run(["aws", "s3", "sync", f"s3://pixtorium-logs-{account}/cf/", path, "--only-show-errors"],
                   check=True)


# W-29: country names for the dashboard (ISO 3166 codes not listed show
# as the code).
COUNTRY_NAMES = {
    "US": "United States", "CA": "Canada", "MX": "Mexico", "BR": "Brazil", "AR": "Argentina",
    "GB": "United Kingdom", "IE": "Ireland", "DE": "Germany", "FR": "France", "NL": "Netherlands",
    "BE": "Belgium", "LU": "Luxembourg", "CH": "Switzerland", "AT": "Austria", "IT": "Italy",
    "ES": "Spain", "PT": "Portugal", "SE": "Sweden", "NO": "Norway", "DK": "Denmark",
    "FI": "Finland", "IS": "Iceland", "PL": "Poland", "CZ": "Czechia", "SK": "Slovakia",
    "HU": "Hungary", "RO": "Romania", "BG": "Bulgaria", "GR": "Greece", "TR": "Türkiye",
    "UA": "Ukraine", "RU": "Russia", "BY": "Belarus", "LT": "Lithuania", "LV": "Latvia",
    "EE": "Estonia", "IL": "Israel", "AE": "United Arab Emirates", "SA": "Saudi Arabia",
    "IN": "India", "PK": "Pakistan", "BD": "Bangladesh", "CN": "China", "HK": "Hong Kong",
    "TW": "Taiwan", "JP": "Japan", "KR": "South Korea", "SG": "Singapore", "MY": "Malaysia",
    "TH": "Thailand", "VN": "Vietnam", "ID": "Indonesia", "PH": "Philippines",
    "AU": "Australia", "NZ": "New Zealand", "ZA": "South Africa", "EG": "Egypt",
    "NG": "Nigeria", "KE": "Kenya", "KZ": "Kazakhstan", "GE": "Georgia", "AM": "Armenia",
    "RS": "Serbia", "HR": "Croatia", "SI": "Slovenia", "CY": "Cyprus", "MD": "Moldova",
    "CL": "Chile", "CO": "Colombia", "PE": "Peru", "?": "Unknown",
}


def tables(s):
    """W-29: the report as small tables of rows, for the dashboard."""
    name = lambda c: COUNTRY_NAMES.get(c, c)
    countries = sorted(set(s["countries"]) | set(s["download_countries"]))
    rows = lambda d, k, v: [{k: a, v: b} for a, b in top(d, 50)]
    return {
        "summary": [{
            "visitors": s["visitors"], "page_views": s["page_views"], "editor_opens": s["app_opens"],
            "same_day_opens": s["same_day"], "editor_loads": s["editor_loads"], "downloads": s["downloads"],
        }],
        "daily": [{"day": d, "visitors": s["days"].get(d, {}).get("landing", 0),
                   "editor_opens": s["days"].get(d, {}).get("app", 0),
                   "downloads": s["download_days"].get(d, 0)}
                  for d in sorted(set(s["days"]) | set(s["download_days"]))],
        "countries": sorted(({"country": name(c), "visitors": s["countries"].get(c, 0),
                              "downloads": s["download_countries"].get(c, 0)} for c in countries),
                            key=lambda r: (-r["downloads"], -r["visitors"], r["country"])),
        "sources": rows(s["sources"], "source", "visitors"),
        "editor_from": rows(s["clicks"], "link", "visitors"),
        "download_systems": rows(s["download_platforms"], "system", "downloads"),
        "download_sources": rows(s["download_sources"], "source", "downloads"),
        "systems": rows(s["systems"], "system", "visitors"),
    }


GEO_DIR = os.path.expanduser("~/.cache/pixtorium")


def geo_table():
    """W-28: this month's DB-IP country table, downloaded once a month to
    ~/.cache/pixtorium (the addresses never leave this computer)."""
    os.makedirs(GEO_DIR, exist_ok=True)
    today = dt.date.today()
    months = [today.strftime("%Y-%m"), (today.replace(day=1) - dt.timedelta(days=1)).strftime("%Y-%m")]
    for m in months:
        path = os.path.join(GEO_DIR, f"dbip-country-lite-{m}.csv.gz")
        if os.path.exists(path):
            return path
    for m in months:
        path = os.path.join(GEO_DIR, f"dbip-country-lite-{m}.csv.gz")
        try:
            # Its server turns away Python's own user agent.
            req = urllib.request.Request(
                f"https://download.db-ip.com/free/dbip-country-lite-{m}.csv.gz",
                headers={"User-Agent": "pixtorium-stats/1.0 (+https://pixtorium.com)"},
            )
            with urllib.request.urlopen(req, timeout=120) as resp, open(path + ".part", "wb") as f:
                f.write(resp.read())
            os.replace(path + ".part", path)
            return path
        except OSError:
            continue
    return None


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--days", type=int, default=30)
    ap.add_argument("--dir", default="build/logs")
    ap.add_argument("--html", default="build/stats.html")
    ap.add_argument("--no-sync", action="store_true")
    ap.add_argument("--exclude-ip", action="append", default=[])
    ap.add_argument("--json", metavar="DIR", help="also write the dashboard's tables (W-29) to DIR")
    a = ap.parse_args(argv)
    os.makedirs(a.dir, exist_ok=True)
    if not a.no_sync:
        sync(a.dir)
    start = (dt.date.today() - dt.timedelta(days=a.days)).isoformat()
    country = Countries.load(geo_table())
    s = analyze(read_dir(a.dir), set(a.exclude_ip), start, country=country, sizes=installer_sizes())
    print(text_report(s, a.days))
    os.makedirs(os.path.dirname(a.html) or ".", exist_ok=True)
    with open(a.html, "w") as f:
        f.write(html_report(s, a.days))
    print(f"\nwrote {a.html}")
    if a.json:
        os.makedirs(a.json, exist_ok=True)
        for k, rows in tables(s).items():
            with open(os.path.join(a.json, f"{k}.json"), "w") as f:
                json.dump(rows, f, indent=1)
        print(f"wrote {a.json}/*.json")


if __name__ == "__main__":
    sys.exit(main())
