"""Tests for stats.py: python3 -m unittest scripts/test_stats.py"""
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(__file__))
import stats  # noqa: E402

HEADER = ["#Version: 1.0",
          "#Fields: date time x-edge-location sc-bytes c-ip cs-method cs(Host) cs-uri-stem sc-status "
          "cs(Referer) cs(User-Agent) cs-uri-query"]
CHROME = "Mozilla/5.0%20(Windows%20NT%2010.0;%20Win64;%20x64)%20AppleWebKit/537.36%20Chrome/120.0%20Safari/537.36"
IPHONE = "Mozilla/5.0%20(iPhone;%20CPU%20iPhone%20OS%2017_0%20like%20Mac%20OS%20X)%20Mobile/15E148%20Safari/604.1"
BOTUA = "Mozilla/5.0%20(compatible;%20Googlebot/2.1)"


def line(date, edge, ip, path, ua, referer="-", query="-", status="200", method="GET"):
    return "\t".join([date, "10:00:00", edge, "100", ip, method, "d.cloudfront.net", path, status,
                      referer, ua, query])


def run(lines, **kw):
    return stats.analyze(stats.parse_log(HEADER + lines), **kw)


class Stats(unittest.TestCase):
    def test_counts_visitors_clicks_and_the_funnel(self):
        s = run([
            line("2026-10-11", "FRA56-P1", "1.1.1.1", "/", CHROME, "https://news.ycombinator.com/"),
            line("2026-10-11", "FRA56-P1", "1.1.1.1", "/", CHROME, "https://news.ycombinator.com/"),
            line("2026-10-11", "FRA56-P1", "1.1.1.1", "/app/", CHROME, "https://pixtorium.com/", "from=hero"),
            line("2026-10-11", "FRA56-P1", "1.1.1.1", "/app/pixtorium-0123456789abcdef_bg.wasm", CHROME),
            line("2026-10-11", "IAD89-C1", "2.2.2.2", "/", IPHONE, "-", "utm_source=newsletter"),
            line("2026-10-11", "SFO53-P2", "3.3.3.3", "/app/", CHROME, "-"),
        ])
        self.assertEqual(s["visitors"], 2)
        self.assertEqual(s["page_views"], 3)
        self.assertEqual(s["app_opens"], 2)
        self.assertEqual(s["same_day"], 1)
        self.assertEqual(s["editor_loads"], 1)
        self.assertEqual(s["clicks"], {"link: hero": 1, "arrived: (direct)": 1})
        self.assertEqual(s["sources"], {"news.ycombinator.com": 1, "newsletter": 1})
        self.assertEqual(s["devices"], {"desktop": 1, "phone": 1})
        self.assertEqual(s["systems"], {"Windows": 1, "iOS": 1})
        self.assertEqual(s["places"], {"FRA": 1, "IAD": 1})

    def test_bots_errors_other_methods_and_excluded_ips_are_left_out(self):
        s = run([
            line("2026-10-11", "FRA56-P1", "9.9.9.9", "/", BOTUA),
            line("2026-10-11", "FRA56-P1", "1.1.1.1", "/", CHROME, status="404"),
            line("2026-10-11", "FRA56-P1", "1.1.1.1", "/", CHROME, method="HEAD"),
            line("2026-10-11", "FRA56-P1", "4.4.4.4", "/", CHROME),
            line("2026-10-11", "FRA56-P1", "5.5.5.5", "/", CHROME),
        ], exclude_ips={"4.4.4.4"})
        self.assertEqual(s["visitors"], 1)
        self.assertEqual(s["bots"], 1)

    def test_a_visitor_is_counted_per_day_and_the_period_starts_where_asked(self):
        s = run([
            line("2026-10-09", "FRA56-P1", "1.1.1.1", "/", CHROME),
            line("2026-10-10", "FRA56-P1", "1.1.1.1", "/", CHROME),
            line("2026-10-11", "FRA56-P1", "1.1.1.1", "/", CHROME),
        ], start="2026-10-10")
        self.assertEqual(s["visitors"], 2)
        self.assertEqual(list(s["days"]), ["2026-10-10", "2026-10-11"])

    def test_untagged_links_and_other_sites_are_told_apart(self):
        s = run([
            line("2026-10-11", "FRA56-P1", "1.1.1.1", "/app/", CHROME, "https://pixtorium.com/"),
            line("2026-10-11", "FRA56-P1", "2.2.2.2", "/app/", CHROME, "https://www.reddit.com/r/x"),
        ])
        self.assertEqual(s["clicks"], {"link: (untagged)": 1, "arrived: reddit.com": 1})

    def test_no_ip_address_reaches_a_report(self):
        s = run([line("2026-10-11", "FRA56-P1", "198.51.100.77", "/", CHROME)])
        text = stats.text_report(s, 30) + stats.html_report(s, 30)
        self.assertNotIn("198.51.100.77", text)

    def test_encoded_values_and_junk_lines_are_handled(self):
        self.assertEqual(stats.unq("a%2520b"), "a b")
        self.assertEqual(stats.unq("-"), "")
        recs = list(stats.parse_log(HEADER + ["", "garbage", "#Comment"]))
        self.assertEqual(recs, [])
        self.assertTrue(stats.is_bot("") and stats.is_bot("curl/8.0"))
        self.assertFalse(stats.is_bot("Mozilla/5.0 (X11; Linux) Firefox/120"))


if __name__ == "__main__":
    unittest.main()
